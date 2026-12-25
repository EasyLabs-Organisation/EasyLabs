//! Whether an action can run now, and if not, why not.

use super::{ActionId, ActionRegistry};
use crate::{AppState, Msg};

/// What the window knows beyond [`AppState`] that decides whether an action can run: the
/// undo list of the document in front, the selection on the canvas, the running tasks.
///
/// The window fills it in each time it shows a menu or the palette; everything starts as
/// "nothing there".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActionFacts {
    /// The document in front has a step to undo.
    pub can_undo: bool,
    /// The document in front has a step to redo.
    pub can_redo: bool,
    /// The number of nodes in the graph shown.
    pub nodes: usize,
    /// The number of selected nodes.
    pub selected_nodes: usize,
    /// The data flows from left to right in the graph shown.
    pub flows_across: bool,
    /// The data flows from top to bottom in the graph shown.
    pub flows_down: bool,
    /// The graph is shown in space, where the tools for its canvas do nothing.
    pub in_space: bool,
    /// The nodes of the graph are given new places right now.
    pub arranging: bool,
    /// A node has the focus on the canvas.
    pub focused_node: bool,
    /// Something on the canvas has the focus: a node, a port, a wire or an output slot.
    pub focused_item: bool,
    /// Copied nodes wait to be pasted.
    pub clipboard_has_nodes: bool,
    /// The number of problems the last check found in the graph shown.
    pub problems: usize,
    /// The number of background tasks and jobs that can be cancelled.
    pub running_tasks: usize,
    /// The number of runs that are training now.
    pub running_runs: usize,
    /// The number of runs that stopped with a checkpoint and can be resumed.
    pub resumable_runs: usize,
    /// A block is chosen, in the library or as the node in focus, that a variant can be
    /// made of.
    pub block_chosen: bool,
    /// The source shown belongs to a variant of the project and can be edited.
    pub editable_source: bool,
    /// An action with a command line was used, so there is a line to copy.
    pub last_command: bool,
    /// The number of runs with a checkpoint that can be exported; none if the area shown does
    /// not offer exports.
    pub exportable_runs: Option<usize>,
    /// The number of groups of seeds that are not finished; none if the area shown does not
    /// offer groups.
    pub open_seed_groups: Option<usize>,
    /// The number of finished runs that can be evaluated; none if the area shown does not
    /// offer evaluations.
    pub evaluable_runs: Option<usize>,
    /// The number of chosen runs that can be deleted; none if runs cannot be deleted in the area
    /// shown.
    pub removable_runs: Option<usize>,
    /// The number of stopped imports of media something is left of; none if the area shown
    /// does not offer media.
    pub unfinished_media: Option<usize>,
    /// The number of installed models that can be taken into the project; none if the area
    /// shown does not offer that.
    pub installed_models: Option<usize>,
    /// The recipe set up has changes that are not saved, or is in no file yet.
    pub recipe_to_save: bool,
    /// A run of the open project goes on or is being started: it keeps the limits it started
    /// with.
    pub limits_held: bool,
}

/// Whether an action can run now.
#[derive(Debug, Clone, PartialEq)]
pub enum Availability {
    /// It can run.
    Enabled,
    /// It cannot run; the text says why and what to do, from [`action_texts`](crate::action_texts).
    Disabled(Msg),
}

impl Availability {
    /// Whether the action can run.
    pub fn is_enabled(&self) -> bool {
        matches!(self, Self::Enabled)
    }

    /// Why the action cannot run, if it cannot.
    pub fn reason(&self) -> Option<&Msg> {
        match self {
            Self::Enabled => None,
            Self::Disabled(reason) => Some(reason),
        }
    }
}

/// Why an action cannot run. Each has a text `action_reason.<name>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    NeedsProject,
    NothingToUndo,
    NothingToRedo,
    NoGraph,
    NothingToSave,
    NoRecipe,
    NoRunRunning,
    NoResumableRun,
    NothingRunning,
    NoBlockChosen,
    NoEditableSource,
    NoCommandYet,
    NothingSelected,
    TooFewSelected,
    ClipboardEmpty,
    GraphEmpty,
    OnlyFlat,
    Arranging,
    FlowsSoAlready,
    NoNodeInFocus,
    NothingInFocus,
    NoProblems,
    NotOfferedHere,
    NoExportableRun,
    NoOpenSeedGroup,
    NoEvaluableRun,
    NoRemovableRun,
    NoUnfinishedMedia,
    NoInstalledModel,
    LimitsHeld,
}

impl Reason {
    fn key(self) -> &'static str {
        match self {
            Self::NeedsProject => "action_reason.needs_project",
            Self::NothingToUndo => "action_reason.nothing_to_undo",
            Self::NothingToRedo => "action_reason.nothing_to_redo",
            Self::NoGraph => "action_reason.no_graph",
            Self::NothingToSave => "action_reason.nothing_to_save",
            Self::NoRecipe => "action_reason.no_recipe",
            Self::NoRunRunning => "action_reason.no_run_running",
            Self::NoResumableRun => "action_reason.no_resumable_run",
            Self::NothingRunning => "action_reason.nothing_running",
            Self::NoBlockChosen => "action_reason.no_block_chosen",
            Self::NoEditableSource => "action_reason.no_editable_source",
            Self::NoCommandYet => "action_reason.no_command_yet",
            Self::NothingSelected => "action_reason.nothing_selected",
            Self::TooFewSelected => "action_reason.too_few_selected",
            Self::ClipboardEmpty => "action_reason.clipboard_empty",
            Self::GraphEmpty => "action_reason.graph_empty",
            Self::OnlyFlat => "action_reason.only_flat",
            Self::Arranging => "action_reason.arranging",
            Self::FlowsSoAlready => "action_reason.flows_so_already",
            Self::NoNodeInFocus => "action_reason.no_node_in_focus",
            Self::NothingInFocus => "action_reason.nothing_in_focus",
            Self::NoProblems => "action_reason.no_problems",
            Self::NotOfferedHere => "action_reason.not_offered_here",
            Self::NoExportableRun => "action_reason.no_exportable_run",
            Self::NoOpenSeedGroup => "action_reason.no_open_seed_group",
            Self::NoEvaluableRun => "action_reason.no_evaluable_run",
            Self::NoRemovableRun => "action_reason.no_removable_run",
            Self::NoUnfinishedMedia => "action_reason.no_unfinished_media",
            Self::NoInstalledModel => "action_reason.no_installed_model",
            Self::LimitsHeld => "action_reason.limits_held",
        }
    }
}

/// The number the area shown gave, if it offers the thing counted.
fn offered(count: Option<usize>) -> Result<usize, Reason> {
    count.ok_or(Reason::NotOfferedHere)
}

/// `Ok` if the area shown offers the thing counted and there is one, else why not.
fn some(count: Option<usize>, none: Reason) -> Result<(), Reason> {
    needs(offered(count)? > 0, none)
}

/// `Ok` if `condition` holds, else `reason`.
fn needs(condition: bool, reason: Reason) -> Result<(), Reason> {
    if condition { Ok(()) } else { Err(reason) }
}

impl ActionRegistry {
    /// Whether `id` can run in `state` with what the window knows (`facts`), and if not,
    /// why not. The first missing condition is named: without a project, that is the
    /// project, not the selection.
    ///
    /// The area shown does not switch an action off: an action of another area, run from the
    /// palette, first shows its area. Its keys apply only where its
    /// [`ShortcutScope`](crate::ShortcutScope) says.
    pub fn availability(
        &self,
        id: ActionId,
        state: &AppState,
        facts: &ActionFacts,
    ) -> Availability {
        match check(id, state, facts) {
            Ok(()) => Availability::Enabled,
            Err(reason) => Availability::Disabled(Msg::new(reason.key())),
        }
    }
}

fn check(id: ActionId, state: &AppState, facts: &ActionFacts) -> Result<(), Reason> {
    use ActionId as A;
    let project = state.project.as_ref();
    let has_project = || needs(project.is_some(), Reason::NeedsProject);
    let has_graph = || {
        has_project()?;
        needs(
            project.is_some_and(|session| session.graph.is_some()),
            Reason::NoGraph,
        )
    };
    let has_canvas = || {
        has_graph()?;
        needs(!facts.in_space, Reason::OnlyFlat)
    };
    let can_arrange = || {
        has_canvas()?;
        needs(!facts.arranging, Reason::Arranging)
    };
    let has_recipe = || {
        has_project()?;
        needs(
            project.is_some_and(|session| !session.info.recipes.is_empty()),
            Reason::NoRecipe,
        )
    };
    let selected = facts.selected_nodes > 0;
    match id {
        A::OpenPalette
        | A::NewProject
        | A::OpenProject
        | A::GoTo(_)
        | A::ToggleArrangement
        | A::OpenSettings
        | A::OpenAbout
        | A::OpenComponents
        | A::TakeOverProject => Ok(()),
        A::Undo => needs(facts.can_undo, Reason::NothingToUndo),
        A::Redo => needs(facts.can_redo, Reason::NothingToRedo),
        A::CloseProject | A::ImportDataset | A::OpenTryOut | A::CreateBlock => has_project(),
        A::SaveGraph => {
            has_graph()?;
            needs(
                project.is_some_and(|session| session.unsaved),
                Reason::NothingToSave,
            )
        }
        A::CheckGraph | A::AddNode | A::OpenCanvasMenu | A::Back | A::FitView => has_graph(),
        A::PanView(_) | A::ZoomIn | A::ZoomOut | A::ZoomReset => has_canvas(),
        A::Arrange => {
            can_arrange()?;
            needs(facts.nodes > 0, Reason::GraphEmpty)
        }
        A::FlowAcross => {
            can_arrange()?;
            needs(!facts.flows_across, Reason::FlowsSoAlready)
        }
        A::FlowDown => {
            can_arrange()?;
            needs(!facts.flows_down, Reason::FlowsSoAlready)
        }
        A::GroupSelection => {
            has_canvas()?;
            needs(facts.selected_nodes > 1, Reason::TooFewSelected)
        }
        A::StartRun => has_recipe(),
        A::PauseRun => needs(facts.running_runs > 0, Reason::NoRunRunning),
        A::ResumeRun => {
            has_project()?;
            needs(facts.resumable_runs > 0, Reason::NoResumableRun)
        }
        A::CancelJob => needs(facts.running_tasks > 0, Reason::NothingRunning),
        A::CreateVariant => {
            has_project()?;
            needs(facts.block_chosen, Reason::NoBlockChosen)
        }
        A::OpenInExternalEditor => {
            has_project()?;
            needs(facts.editable_source, Reason::NoEditableSource)
        }
        A::CopyCommandLine => needs(facts.last_command, Reason::NoCommandYet),
        A::DeleteSelection => {
            has_graph()?;
            needs(selected || facts.focused_item, Reason::NothingSelected)
        }
        A::DuplicateSelection | A::CopySelection | A::MoveSelection { .. } => {
            has_graph()?;
            needs(selected, Reason::NothingSelected)
        }
        A::PasteSelection => {
            has_graph()?;
            needs(facts.clipboard_has_nodes, Reason::ClipboardEmpty)
        }
        A::SelectAll | A::FocusMove(_) => {
            has_graph()?;
            needs(facts.nodes > 0, Reason::GraphEmpty)
        }
        A::ToggleSelection | A::RenameNode | A::OpenInspector => {
            has_graph()?;
            needs(facts.focused_node, Reason::NoNodeInFocus)
        }
        A::Activate => {
            has_graph()?;
            needs(facts.focused_item, Reason::NothingInFocus)
        }
        A::NextProblem | A::PreviousProblem => {
            has_graph()?;
            needs(facts.problems > 0, Reason::NoProblems)
        }
        A::StartSeedGroup => {
            has_recipe()?;
            offered(facts.open_seed_groups).map(|_| ())
        }
        A::ImportMedia => {
            has_project()?;
            offered(facts.unfinished_media).map(|_| ())
        }
        A::ExportRun => {
            has_project()?;
            some(facts.exportable_runs, Reason::NoExportableRun)
        }
        A::ResumeSeedGroup => {
            has_project()?;
            some(facts.open_seed_groups, Reason::NoOpenSeedGroup)
        }
        A::EvaluateRun => {
            has_project()?;
            some(facts.evaluable_runs, Reason::NoEvaluableRun)
        }
        A::RemoveRun => {
            has_project()?;
            some(facts.removable_runs, Reason::NoRemovableRun)
        }
        A::RemoveMediaLeftovers => {
            has_project()?;
            some(facts.unfinished_media, Reason::NoUnfinishedMedia)
        }
        A::TakeModel => {
            has_project()?;
            some(facts.installed_models, Reason::NoInstalledModel)
        }
        A::SaveRecipe => {
            has_project()?;
            needs(facts.recipe_to_save, Reason::NothingToSave)
        }
        A::ChangeLimits => {
            has_project()?;
            needs(!facts.limits_held, Reason::LimitsHeld)
        }
    }
}
