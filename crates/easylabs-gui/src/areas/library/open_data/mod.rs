//! "Models & data": the open models and datasets of the library that ships with the
//! program. The list pane shows each entry as a card with its kind, publisher, size, licence
//! and state, and one main action, all in one column; the detail pane shows the chosen entry
//! alone: what loading means before the click, the consent, progress, stop, going on, deleting
//! and a look at the source. One entry is chosen from the start, so the details are never empty.
//! Where the two panes are tabs, a card brings the details to the front.
//!
//! Opening the area reads only the disk. The network is reached only after a click that agrees
//! to load an entry, or on "Check the sources", and only through the transport of the window.

mod cards;
mod detail;
mod side;
mod work;

pub(crate) use detail::show as show_detail;
pub(crate) use side::{show as show_list, status};
pub(crate) use work::{
    folder as library_folder, has_models, limits as library_limits, ships_models,
};

use super::{
    failure::Failure,
    numbers,
    shown::{Address, visible},
    take_model::{self, TakeModelPart},
    words::Words,
};
use crate::areas::design::Tone;
use crate::areas::{AreaContext, ShellRequest};
use easylabs_components::{
    Deleted, Library as ModelLibrary, LibraryCatalog, LibraryKind, LibraryRow, LibraryState,
    Loaded, SourceCheck, VerifyError,
};
use easylabs_egui_kit::Sign;
use easylabs_theme::Role;
use easylabs_workbench::{
    ActionId, Area, EasyLabsHome, PaneKind, Progress, TaskId, TaskPoll, TaskRunner,
};
use std::{path::PathBuf, sync::Arc};
use work::{Done, Kind, Running, Snapshot};

/// Which kinds of entry the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum KindFilter {
    #[default]
    All,
    /// Models and tokenizers.
    Models,
    Datasets,
}

/// Which entries the list shows by state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum StateFilter {
    #[default]
    All,
    /// Loaded, also when damaged or with a newer version listed.
    Here,
    /// Released and not here yet.
    Loadable,
    /// Listed, but not released for loading.
    NotReleased,
}

/// What the person chooses and types in the section.
#[derive(Debug, Clone, Default)]
pub(crate) struct ModelsView {
    pub(crate) query: String,
    pub(crate) kind: KindFilter,
    pub(crate) state: StateFilter,
    /// The entry whose details are shown; as soon as the library is read, there is one.
    pub(crate) selected: Option<String>,
    /// The entry whose deletion waits for "Delete" a second time.
    pub(crate) confirm_delete: Option<String>,
    /// The details go back to their top at the next frame: after a click that changes the
    /// entry, its result shows where the details begin.
    pub(crate) details_to_top: bool,
    /// The entry whose details were drawn last; another one starts at the top.
    pub(crate) details_of: Option<String>,
    /// Whether the window is arranged for experts: what few need starts open for them.
    pub(crate) expert: bool,
    /// Whether the window shows either the cards or the details, as tabs, not both of them
    /// beside each other.
    pub(crate) in_tabs: bool,
}

impl ModelsView {
    /// Whether the search or a filter leaves entries out.
    pub(crate) fn narrows(&self) -> bool {
        !self.query.trim().is_empty()
            || self.kind != KindFilter::All
            || self.state != StateFilter::All
    }
}

/// The result of the last load or deletion of an entry, shown with it.
#[derive(Debug, Clone)]
pub(crate) enum Outcome {
    Loaded(Loaded),
    Deleted(Deleted),
    LoadFailed(Failure),
    DeleteFailed(Failure),
}

/// What the last look at the sources found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Checked {
    pub(crate) current: usize,
    pub(crate) moved: usize,
    pub(crate) failed: usize,
}

/// What the section asks for while it draws; done after the frame's drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    Load {
        id: String,
    },
    Stop {
        id: String,
    },
    Delete {
        id: String,
    },
    Check {
        ids: Vec<String>,
    },
    ShowFiles {
        id: String,
    },
    OpenLink(String),
    Reopen,
    /// Take the model `id` into the open project.
    TakeIntoProject {
        id: String,
    },
    /// Add the file of the loaded dataset `id` to the open project.
    AddToProject {
        id: String,
    },
    /// Show the area Start, where a project is opened or made.
    GoToStart,
    /// Bring the details of the chosen entry to the front, where they are behind the cards.
    ShowDetails,
    /// Bring the cards to the front, where they are behind the details.
    ShowCards,
}

/// Everything the section holds between frames.
#[derive(Default)]
pub(crate) struct Models {
    pub(crate) library: Option<Arc<ModelLibrary>>,
    pub(crate) snapshot: Option<Snapshot>,
    pub(crate) open_failure: Option<Failure>,
    pub(crate) running: Vec<Running>,
    pub(crate) outcomes: Vec<(String, Outcome)>,
    pub(crate) checked: Option<Checked>,
    pub(crate) show_failure: Option<Failure>,
    pub(crate) view: ModelsView,
    pub(crate) take: TakeModelPart,
    started: bool,
    /// The catalog to open instead of the one that ships.
    catalog: Option<LibraryCatalog>,
}

impl Models {
    /// The section with `catalog` instead of the catalog that ships.
    pub(crate) fn with_catalog(catalog: LibraryCatalog) -> Self {
        Self {
            catalog: Some(catalog),
            ..Self::default()
        }
    }

    /// Whether the library has not been opened yet.
    pub(crate) fn needs_open(&self) -> bool {
        !self.started
    }

    /// Opens the library on `tasks`; reads the disk only.
    pub(crate) fn start_open(
        &mut self,
        tasks: &TaskRunner,
        home: EasyLabsHome,
        network: crate::services::LibraryNetwork,
    ) {
        self.started = true;
        self.running
            .push(work::spawn_open(tasks, home, network, self.catalog.clone()));
    }

    /// The rows of the library in catalog order; empty until it is read.
    pub(crate) fn rows(&self) -> &[LibraryRow] {
        self.snapshot
            .as_ref()
            .map_or(&[][..], |snapshot| snapshot.view.rows.as_slice())
    }

    /// Whether the list has an entry of `kind`.
    pub(crate) fn has_kind(&self, kind: KindFilter) -> bool {
        self.rows().iter().any(|row| of_kind(kind, row))
    }

    /// Whether the list has an entry in `state`.
    pub(crate) fn has_state(&self, state: StateFilter) -> bool {
        self.rows().iter().any(|row| in_state(state, row))
    }

    /// The row of `id`.
    pub(crate) fn row(&self, id: &str) -> Option<&LibraryRow> {
        self.rows().iter().find(|row| row.entry.id == id)
    }

    /// The row whose details are shown.
    pub(crate) fn selected_row(&self) -> Option<&LibraryRow> {
        self.row(self.view.selected.as_deref()?)
    }

    /// Chooses `id` for the details. The question whether another entry is to be deleted is
    /// dropped, and so is what did not open for that one.
    pub(crate) fn select(&mut self, id: String) {
        if self.view.selected.as_deref() == Some(id.as_str()) {
            return;
        }
        self.view.confirm_delete = None;
        self.show_failure = None;
        self.view.selected = Some(id);
    }

    /// Chooses an entry while none is chosen: the first dataset a run can learn from, else the
    /// first card, so that the way to it stands there at once. The keyboard focus stays where
    /// it is.
    fn choose_first(&mut self) {
        if self.selected_row().is_some() {
            return;
        }
        let rows = self.rows();
        let first = rows
            .iter()
            .find(|row| trains(row))
            .or_else(|| rows.iter().find(|row| of_kind(KindFilter::Models, row)))
            .or_else(|| rows.first())
            .map(|row| row.entry.id.clone());
        if let Some(id) = first {
            self.select(id);
        }
    }

    /// Where the files of `id` are once it is loaded; reads nothing from the disk.
    pub(crate) fn files_place(&self, id: &str) -> Option<PathBuf> {
        self.library.as_ref()?.files_place(id)
    }

    /// [`Models::files_place`] as it is shown: from the EasyLabs folder on, so that the
    /// window does not spell out the folders of the person, and with `/` between its parts
    /// on every system, like the paths inside a project.
    pub(crate) fn files_place_in_home(&self, id: &str) -> Option<String> {
        let library = self.library.as_ref()?;
        let place = library.files_place(id)?;
        let inside = place.strip_prefix(library.layout().root()).ok()?;
        let mut shown = work::FOLDER.to_owned();
        for part in inside {
            shown.push('/');
            shown.push_str(&part.to_string_lossy());
        }
        Some(shown)
    }

    /// The task that loads `id`, if one runs.
    pub(crate) fn load_of(&self, id: &str) -> Option<&Running> {
        self.running
            .iter()
            .find(|running| matches!(&running.kind, Kind::Load { id: loading } if loading == id))
    }

    /// The share of the running load of `id`, from 0 to 1, as far as it reported.
    pub(crate) fn share(&self, id: &str) -> Option<f32> {
        let running = self.load_of(id)?;
        Some(
            running
                .progress
                .as_ref()
                .and_then(Progress::fraction)
                .unwrap_or(0.0),
        )
    }

    /// Whether a load or a deletion of `id` runs.
    pub(crate) fn busy(&self, id: &str) -> bool {
        self.running.iter().any(|running| match &running.kind {
            Kind::Load { id: other } | Kind::Delete { id: other } => other == id,
            _ => false,
        })
    }

    /// The loads that run: the task, the entry and how far it is.
    pub(crate) fn loads(&self) -> impl Iterator<Item = (TaskId, &str, Option<&Progress>)> {
        self.running
            .iter()
            .filter_map(|running| match &running.kind {
                Kind::Load { id } => {
                    Some((running.handle.id(), id.as_str(), running.progress.as_ref()))
                }
                _ => None,
            })
    }

    /// Whether a deletion runs.
    pub(crate) fn deletes(&self) -> bool {
        self.running
            .iter()
            .any(|running| matches!(running.kind, Kind::Delete { .. }))
    }

    /// Whether the sources are being asked.
    pub(crate) fn checking(&self) -> bool {
        self.running
            .iter()
            .any(|running| running.kind == Kind::Check)
    }

    /// The outcome shown with `id`.
    pub(crate) fn outcome(&self, id: &str) -> Option<&Outcome> {
        self.outcomes
            .iter()
            .find(|(entry, _)| entry == id)
            .map(|(_, outcome)| outcome)
    }

    fn set_outcome(&mut self, id: String, outcome: Option<Outcome>) {
        self.outcomes.retain(|(entry, _)| *entry != id);
        if let Some(outcome) = outcome {
            if self.view.selected.as_deref() == Some(id.as_str()) {
                self.view.details_to_top = true;
            }
            self.outcomes.push((id, outcome));
        }
    }

    /// Notes whether the page or the folder of an entry opened, after the last click on one. If
    /// it did not, the details say so where they begin.
    fn set_show_failure(&mut self, failure: Option<Failure>) {
        if failure.is_some() {
            self.view.details_to_top = true;
        }
        self.show_failure = failure;
    }

    /// The rows the filters let through, in catalog order.
    pub(crate) fn shown_rows(&self) -> Vec<&LibraryRow> {
        self.rows()
            .iter()
            .filter(|row| passes(&self.view, row))
            .collect()
    }

    /// Asks the task `task` of the section to stop; `false` if it is not one of the
    /// section.
    pub(crate) fn cancel(&mut self, task: TaskId) -> bool {
        if self.take.cancel(task) {
            return true;
        }
        let Some(running) = self
            .running
            .iter()
            .find(|running| running.handle.id() == task)
        else {
            return false;
        };
        if let Some(signal) = &running.cancel {
            signal.cancel();
        }
        running.handle.cancel();
        true
    }

    /// Collects the results of the tasks that ended, and has an entry chosen once there is one.
    pub(crate) fn poll(&mut self, ctx: &mut AreaContext<'_>) {
        self.take.update(ctx);
        let mut index = 0;
        while index < self.running.len() {
            match self.running[index].handle.poll() {
                TaskPoll::Running(progress) => {
                    self.running[index].progress = progress;
                    index += 1;
                }
                TaskPoll::Done(result) => {
                    let running = self.running.remove(index);
                    match result {
                        Ok(done) => self.take(done, ctx),
                        Err(failure) => self.failed_task(&running.kind, Failure::Task(failure)),
                    }
                }
                TaskPoll::Cancelled | TaskPoll::Collected => {
                    self.running.remove(index);
                }
            }
        }
        self.choose_first();
    }

    fn failed_task(&mut self, kind: &Kind, failure: Failure) {
        match kind {
            Kind::Open => self.open_failure = Some(failure),
            Kind::Load { id } => self.set_outcome(id.clone(), Some(Outcome::LoadFailed(failure))),
            Kind::Delete { id } => {
                self.set_outcome(id.clone(), Some(Outcome::DeleteFailed(failure)));
            }
            Kind::Check | Kind::Show => self.set_show_failure(Some(failure)),
        }
    }

    /// Takes `snapshot` unless a newer one is there. Two loads that end one shortly after the
    /// other can bring theirs in the other order, and the older one still shows the load
    /// that has ended as going on.
    fn renew(&mut self, snapshot: Snapshot) {
        let known = self.snapshot.as_ref().map_or(0, |known| known.number);
        if snapshot.number > known {
            self.snapshot = Some(snapshot);
        }
    }

    /// The name of `id` for people.
    pub(crate) fn name_of(&self, id: &str) -> String {
        visible(
            self.row(id).map_or(id, |row| row.entry.name.as_str()),
            false,
        )
    }

    fn take(&mut self, done: Done, ctx: &mut AreaContext<'_>) {
        let words = Words::new(ctx.texts).ok();
        let mut announce = |key: &str, args: &[(&str, &str)]| {
            if let Some(words) = &words {
                ctx.request(ShellRequest::Announce(words.f(key, args)));
            }
        };
        match done {
            Done::Opened(Ok((library, snapshot))) => {
                self.library = Some(library);
                self.renew(snapshot);
                self.open_failure = None;
            }
            Done::Opened(Err(failure)) => self.open_failure = Some(failure),
            Done::Loaded {
                id,
                result,
                snapshot,
            } => {
                self.renew(snapshot);
                let name = self.name_of(&id);
                let outcome = match result {
                    Ok(loaded) => {
                        announce("models_announce.loaded", &[("name", &name)]);
                        Outcome::Loaded(loaded)
                    }
                    Err(failure) => {
                        let key = if failure.is_cancel() {
                            "models_announce.stopped"
                        } else {
                            "models_announce.load_failed"
                        };
                        announce(key, &[("name", &name)]);
                        Outcome::LoadFailed(failure)
                    }
                };
                self.set_outcome(id, Some(outcome));
            }
            Done::Deleted {
                id,
                result,
                snapshot,
            } => {
                self.renew(snapshot);
                let name = self.name_of(&id);
                let outcome = match result {
                    Ok(deleted) => {
                        announce("models_announce.deleted", &[("name", &name)]);
                        Outcome::Deleted(deleted)
                    }
                    Err(failure) => {
                        announce("models_announce.delete_failed", &[("name", &name)]);
                        Outcome::DeleteFailed(failure)
                    }
                };
                self.set_outcome(id, Some(outcome));
            }
            Done::Checked { results, snapshot } => {
                self.renew(snapshot);
                let mut checked = Checked {
                    current: 0,
                    moved: 0,
                    failed: 0,
                };
                for (_, result) in &results {
                    match result {
                        Ok(SourceCheck::Current) => checked.current += 1,
                        Ok(SourceCheck::Moved { .. }) => checked.moved += 1,
                        Ok(SourceCheck::Failed { .. } | SourceCheck::Unchecked) | Err(_) => {
                            checked.failed += 1;
                        }
                    }
                }
                announce(
                    "models_announce.checked",
                    &[
                        ("moved", &checked.moved.to_string()),
                        ("failed", &checked.failed.to_string()),
                    ],
                );
                self.checked = Some(checked);
            }
            Done::Shown(result) => self.set_show_failure(result.err()),
        }
    }

    /// Does what the panes asked for this frame.
    pub(crate) fn run(&mut self, actions: Vec<Action>, ctx: &mut AreaContext<'_>) {
        let network = ctx.services.library.clone();
        for action in actions {
            match action {
                Action::Reopen => {
                    self.open_failure = None;
                    self.started = true;
                    self.running.push(work::spawn_open(
                        ctx.tasks,
                        ctx.services.home.clone(),
                        network.clone(),
                        self.catalog.clone(),
                    ));
                }
                Action::Load { id } => {
                    self.view.details_to_top = true;
                    let Some(library) = self.library.clone() else {
                        continue;
                    };
                    if self.busy(&id) {
                        continue;
                    }
                    self.set_outcome(id.clone(), None);
                    match library.offer(&id) {
                        Ok(offer) => {
                            let name = self.name_of(&id);
                            self.running.push(work::spawn_load(
                                ctx.tasks,
                                library,
                                offer.agree(),
                                name,
                                network.clone(),
                            ));
                        }
                        Err(error) => {
                            self.set_outcome(id, Some(Outcome::LoadFailed(Failure::Models(error))));
                        }
                    }
                }
                Action::Stop { id } => {
                    let task = self.load_of(&id).map(|running| running.handle.id());
                    if let Some(task) = task {
                        self.cancel(task);
                    }
                }
                Action::Delete { id } => {
                    self.view.details_to_top = true;
                    let Some(library) = self.library.clone() else {
                        continue;
                    };
                    if self.busy(&id) {
                        continue;
                    }
                    self.view.confirm_delete = None;
                    self.set_outcome(id.clone(), None);
                    let name = self.name_of(&id);
                    self.running.push(work::spawn_delete(
                        ctx.tasks,
                        library,
                        id,
                        name,
                        network.clone(),
                    ));
                }
                Action::Check { ids } => {
                    if let Some(library) = self.library.clone()
                        && !self.checking()
                    {
                        self.checked = None;
                        self.running.push(work::spawn_check(
                            ctx.tasks,
                            library,
                            ids,
                            network.clone(),
                        ));
                    }
                }
                Action::TakeIntoProject { id } => {
                    take_model::take(self, &id, ctx);
                }
                Action::AddToProject { id } => {
                    let file = self.row(&id).filter(|row| trains(row)).and_then(|row| {
                        let path = &row.entry.files.first()?.path;
                        Some(self.files_place(&id)?.join(path))
                    });
                    if let Some(file) = file {
                        ctx.request(ShellRequest::AddData { file });
                    }
                }
                Action::GoToStart => {
                    ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Start)));
                }
                Action::ShowDetails => {
                    ctx.request(ShellRequest::ShowPane(PaneKind::BlockDetail));
                }
                Action::ShowCards => {
                    ctx.request(ShellRequest::ShowPane(PaneKind::BlockList));
                }
                Action::ShowFiles { id } => {
                    if let Some(library) = self.library.clone() {
                        self.show_failure = None;
                        self.running.push(work::spawn_show_files(
                            ctx.tasks,
                            library,
                            std::sync::Arc::clone(&ctx.services.opener),
                            id,
                        ));
                    }
                }
                Action::OpenLink(address) => {
                    self.show_failure = None;
                    if Address::may_open(&address) {
                        self.running.push(work::spawn_show(
                            ctx.tasks,
                            Arc::clone(&ctx.services.opener),
                            PathBuf::from(address),
                            true,
                        ));
                    } else {
                        self.set_show_failure(Some(Failure::Library(
                            super::error::LibraryError::AddressRefused {
                                address: visible(&address, false),
                            },
                        )));
                    }
                }
            }
        }
    }
}

/// Whether a run can learn from `row`: a dataset of one file of plain text.
pub(crate) fn trains(row: &LibraryRow) -> bool {
    row.entry.kind == LibraryKind::Dataset
        && matches!(row.entry.files.as_slice(), [file] if file.path.to_ascii_lowercase().ends_with(".txt"))
}

/// Whether `row` is a dataset no run can learn from yet.
pub(crate) fn only_to_look_at(row: &LibraryRow) -> bool {
    row.entry.kind == LibraryKind::Dataset && !trains(row)
}

/// Whether `row` is of `kind`.
pub(crate) fn of_kind(kind: KindFilter, row: &LibraryRow) -> bool {
    match kind {
        KindFilter::All => true,
        KindFilter::Models => matches!(row.entry.kind, LibraryKind::Model | LibraryKind::Tokenizer),
        KindFilter::Datasets => row.entry.kind == LibraryKind::Dataset,
    }
}

/// Whether `row` is in `state`.
fn in_state(state: StateFilter, row: &LibraryRow) -> bool {
    match state {
        StateFilter::All => true,
        StateFilter::Here => matches!(
            row.state,
            LibraryState::Present { .. }
                | LibraryState::Damaged { .. }
                | LibraryState::UpdateAvailable { .. }
        ),
        StateFilter::Loadable => matches!(row.state, LibraryState::NotLoaded { .. }),
        StateFilter::NotReleased => matches!(row.state, LibraryState::NotReleased { .. }),
    }
}

/// Whether `row` passes the filters of `view`.
fn passes(view: &ModelsView, row: &LibraryRow) -> bool {
    if !of_kind(view.kind, row) || !in_state(view.state, row) {
        return false;
    }
    let query = view.query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    [
        row.entry.id.as_str(),
        row.entry.name.as_str(),
        row.entry.publisher.as_str(),
        row.entry.license.spdx.as_str(),
        row.entry.summary.en.as_str(),
        row.entry.summary.de.as_str(),
    ]
    .iter()
    .any(|text| text.to_lowercase().contains(&query))
}

/// The name of the kind of `kind`.
pub(crate) fn kind_name(words: &Words<'_>, kind: LibraryKind) -> String {
    words.g(kind.text_key(), &[])
}

/// The size of the entry of `row`, or that it is not checked yet.
pub(crate) fn size_text(words: &Words<'_>, row: &LibraryRow) -> String {
    row.entry.known_total_bytes().map_or_else(
        || words.t("models.size_unchecked"),
        |bytes| numbers::size(bytes, words.language()),
    )
}

/// The state of `row` in words, with the colour that carries its meaning too: a state that
/// is done, needs attention or failed comes with its sign. A load of this window that runs
/// gives its share.
pub(crate) fn state_word(models: &Models, words: &Words<'_>, row: &LibraryRow) -> (String, Tone) {
    if let Some(share) = models.share(&row.entry.id) {
        let percent = ((share * 100.0).round() as u64).to_string();
        return (
            words.g("library_state.loading", &[("percent", &percent)]),
            Role::Accent.into(),
        );
    }
    let role: Tone = match &row.state {
        LibraryState::NotReleased { .. } => Sign::Attention.into(),
        LibraryState::NotLoaded { partial_bytes } if *partial_bytes > 0 => Role::Info.into(),
        LibraryState::NotLoaded { .. } => Role::TextMuted.into(),
        LibraryState::Loading { .. } => Role::Accent.into(),
        LibraryState::Present {
            checked: easylabs_components::Checked::NotSince,
            ..
        } => Role::Info.into(),
        LibraryState::Present { .. } => Sign::Done.into(),
        LibraryState::Damaged { .. } => Sign::Problem.into(),
        LibraryState::UpdateAvailable { .. } => Role::Info.into(),
    };
    let text = match &row.state {
        LibraryState::Loading { progress } => words.g(
            "library_state.loading",
            &[("percent", &progress.percent().to_string())],
        ),
        LibraryState::NotLoaded { partial_bytes } if *partial_bytes > 0 => words.f(
            "models.partly_here",
            &[("size", &numbers::size(*partial_bytes, words.language()))],
        ),
        state => words.g(state.text_key(), &[]),
    };
    (text, role)
}

/// Whether the card of `row` says its state. That nothing of an entry is here yet is the usual
/// case, and the button that loads it says so already.
pub(crate) fn tells_state(models: &Models, row: &LibraryRow) -> bool {
    models.share(&row.entry.id).is_some()
        || !matches!(row.state, LibraryState::NotLoaded { partial_bytes: 0 })
}

/// Whether the source offers a newer revision than the one the list names.
pub(crate) fn source_moved(row: &LibraryRow) -> bool {
    matches!(row.source, SourceCheck::Moved { .. })
}

/// The failure of showing the files of `id` when they are not in place.
pub(crate) fn not_in_place(id: &str) -> Failure {
    Failure::Verify(VerifyError::NotInstalled { id: id.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_components::LibraryView;

    #[test]
    fn what_was_read_earlier_never_replaces_what_was_read_later() {
        let read = |number| Snapshot {
            number,
            view: LibraryView {
                catalog_revision: 1,
                rows: Vec::new(),
                used_bytes: 0,
            },
            free: None,
        };
        let mut models = Models::default();
        for (arrives, shown) in [(1, 1), (3, 3), (2, 3), (4, 4)] {
            models.renew(read(arrives));
            let number = models.snapshot.as_ref().map(|snapshot| snapshot.number);
            assert_eq!(number, Some(shown), "after number {arrives} arrived");
        }
    }
}
