//! The names of the actions.

use crate::{Area, Msg};

/// A direction on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Direction {
    /// To the left.
    Left,
    /// To the right.
    Right,
    /// Up.
    Up,
    /// Down.
    Down,
}

impl Direction {
    /// Every direction.
    pub const ALL: [Direction; 4] = [Self::Left, Self::Right, Self::Up, Self::Down];
}

/// Everything the user can tell the window to do, by menu, key or command palette.
///
/// The actions on the canvas follow the key table of the graph editor. Inside the canvas
/// the same action can mean slightly different things depending on what has the focus: the
/// arrow keys ([`FocusMove`](Self::FocusMove)) move between nodes, between the ports of a
/// node, or between the candidates while connecting; the canvas decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActionId {
    /// Undo the last change of the document in front.
    Undo,
    /// Redo what was undone.
    Redo,
    /// Open the command palette.
    OpenPalette,
    /// Create a project from a template.
    NewProject,
    /// Open a project folder.
    OpenProject,
    /// Close the open project.
    CloseProject,
    /// Save the graph shown.
    SaveGraph,
    /// Check the graph shown with the core.
    CheckGraph,
    /// Start a training run.
    StartRun,
    /// Stop a run with a checkpoint so that it can be resumed (the core has no pause).
    PauseRun,
    /// Resume a run from its last checkpoint.
    ResumeRun,
    /// Cancel the running background task or job.
    CancelJob,
    /// Add a data file to the project.
    ImportDataset,
    /// Search a block and add it as a node where the focus is.
    AddNode,
    /// Delete the selected nodes, or the wire in focus.
    DeleteSelection,
    /// Duplicate the selected nodes.
    DuplicateSelection,
    /// Copy the selected nodes as a piece of graph.
    CopySelection,
    /// Paste copied nodes; their ids are renamed where they clash.
    PasteSelection,
    /// Select every node.
    SelectAll,
    /// Select or deselect the node in focus.
    ToggleSelection,
    /// Move the focus in a direction.
    FocusMove(Direction),
    /// On a node: into its ports; on an output: start connecting; while connecting: confirm.
    Activate,
    /// One level back; cancels connecting, dragging and selecting with a frame.
    Back,
    /// Move the selection by one grid step, or by four with `far`.
    MoveSelection {
        /// Where to.
        direction: Direction,
        /// Four grid steps instead of one.
        far: bool,
    },
    /// Move the view.
    PanView(Direction),
    /// Rename the node in focus.
    RenameNode,
    /// Show the node in focus in the inspector.
    OpenInspector,
    /// Open the menu of the canvas, as a right click does: for what is chosen, or else for
    /// the canvas.
    OpenCanvasMenu,
    /// Zoom in around the centre.
    ZoomIn,
    /// Zoom out around the centre.
    ZoomOut,
    /// Show the graph at its full size: zoom to 100 %.
    ZoomReset,
    /// Fit the whole graph into the view.
    FitView,
    /// Give every node a new place, so that wires cross as little as possible.
    Arrange,
    /// Let the data flow from left to right, with the places of the nodes for that direction.
    FlowAcross,
    /// Let the data flow from top to bottom, with the places of the nodes for that direction.
    FlowDown,
    /// Put the selected nodes in a named group.
    GroupSelection,
    /// Go to the next problem of the graph.
    NextProblem,
    /// Go to the previous problem of the graph.
    PreviousProblem,
    /// Show an area.
    GoTo(Area),
    /// Switch between the arrangements Simple and Expert.
    ToggleArrangement,
    /// Open the window "Try it".
    OpenTryOut,
    /// Open the settings.
    OpenSettings,
    /// Open "About EasyLabs": the version and the licences.
    OpenAbout,
    /// Ask how much of this computer the runs of the open project may use.
    ChangeLimits,
    /// Open the components that can be added.
    OpenComponents,
    /// Make a new block in the project, which works at once and can be changed.
    CreateBlock,
    /// Copy the chosen block into the project as a variant that can be changed.
    CreateVariant,
    /// Open the source of a variant in the editor of the system.
    OpenInExternalEditor,
    /// Copy the command line of the last action that has one.
    CopyCommandLine,
    /// Export the model of a run to a folder other programs read.
    ExportRun,
    /// Repeat the recipe with several seeds.
    StartSeedGroup,
    /// Go on with a group of seeds that is not finished.
    ResumeSeedGroup,
    /// Measure trained runs on data, without training.
    EvaluateRun,
    /// Take a folder of pictures, sounds or videos into the project.
    ImportMedia,
    /// Remove what is left of a stopped import of media.
    RemoveMediaLeftovers,
    /// Take an installed model into the project, so that runs can start from it.
    TakeModel,
    /// Take a project of the earlier application over into a new one.
    TakeOverProject,
    /// Save the recipe.
    SaveRecipe,
    /// Delete the chosen runs with everything that belongs to them.
    RemoveRun,
}

impl ActionId {
    /// Every action, in the order of the standard list.
    pub fn all() -> Vec<ActionId> {
        let mut all = vec![
            Self::Undo,
            Self::Redo,
            Self::OpenPalette,
            Self::NewProject,
            Self::OpenProject,
            Self::CloseProject,
            Self::SaveGraph,
            Self::CheckGraph,
            Self::StartRun,
            Self::PauseRun,
            Self::ResumeRun,
            Self::CancelJob,
            Self::ImportDataset,
            Self::AddNode,
            Self::DeleteSelection,
            Self::DuplicateSelection,
            Self::CopySelection,
            Self::PasteSelection,
            Self::SelectAll,
            Self::ToggleSelection,
        ];
        all.extend(Direction::ALL.map(Self::FocusMove));
        all.extend([Self::Activate, Self::Back]);
        for far in [false, true] {
            all.extend(Direction::ALL.map(|direction| Self::MoveSelection { direction, far }));
        }
        all.extend(Direction::ALL.map(Self::PanView));
        all.extend([
            Self::RenameNode,
            Self::OpenInspector,
            Self::OpenCanvasMenu,
            Self::ZoomIn,
            Self::ZoomOut,
            Self::ZoomReset,
            Self::FitView,
            Self::Arrange,
            Self::FlowAcross,
            Self::FlowDown,
            Self::GroupSelection,
            Self::NextProblem,
            Self::PreviousProblem,
        ]);
        all.extend(Area::ALL.map(Self::GoTo));
        all.extend([
            Self::ToggleArrangement,
            Self::OpenTryOut,
            Self::OpenSettings,
            Self::OpenAbout,
            Self::ChangeLimits,
            Self::OpenComponents,
            Self::CreateBlock,
            Self::CreateVariant,
            Self::OpenInExternalEditor,
            Self::CopyCommandLine,
            Self::ExportRun,
            Self::StartSeedGroup,
            Self::ResumeSeedGroup,
            Self::EvaluateRun,
            Self::ImportMedia,
            Self::RemoveMediaLeftovers,
            Self::TakeModel,
            Self::TakeOverProject,
            Self::SaveRecipe,
            Self::RemoveRun,
        ]);
        all
    }

    /// The name of the action in the settings file and in the keys of its texts:
    /// `start_run`, `focus_left`, `go_to_design`.
    pub fn name(self) -> &'static str {
        use Direction::{Down, Left, Right, Up};
        match self {
            Self::Undo => "undo",
            Self::Redo => "redo",
            Self::OpenPalette => "open_palette",
            Self::NewProject => "new_project",
            Self::OpenProject => "open_project",
            Self::CloseProject => "close_project",
            Self::SaveGraph => "save_graph",
            Self::CheckGraph => "check_graph",
            Self::StartRun => "start_run",
            Self::PauseRun => "pause_run",
            Self::ResumeRun => "resume_run",
            Self::CancelJob => "cancel_job",
            Self::ImportDataset => "import_dataset",
            Self::AddNode => "add_node",
            Self::DeleteSelection => "delete_selection",
            Self::DuplicateSelection => "duplicate_selection",
            Self::CopySelection => "copy_selection",
            Self::PasteSelection => "paste_selection",
            Self::SelectAll => "select_all",
            Self::ToggleSelection => "toggle_selection",
            Self::FocusMove(Left) => "focus_left",
            Self::FocusMove(Right) => "focus_right",
            Self::FocusMove(Up) => "focus_up",
            Self::FocusMove(Down) => "focus_down",
            Self::Activate => "activate",
            Self::Back => "back",
            Self::MoveSelection { direction, far } => match (direction, far) {
                (Left, false) => "move_left",
                (Right, false) => "move_right",
                (Up, false) => "move_up",
                (Down, false) => "move_down",
                (Left, true) => "move_far_left",
                (Right, true) => "move_far_right",
                (Up, true) => "move_far_up",
                (Down, true) => "move_far_down",
            },
            Self::PanView(Left) => "pan_left",
            Self::PanView(Right) => "pan_right",
            Self::PanView(Up) => "pan_up",
            Self::PanView(Down) => "pan_down",
            Self::RenameNode => "rename_node",
            Self::OpenInspector => "open_inspector",
            Self::OpenCanvasMenu => "open_canvas_menu",
            Self::ZoomIn => "zoom_in",
            Self::ZoomOut => "zoom_out",
            Self::ZoomReset => "zoom_reset",
            Self::FitView => "fit_view",
            Self::Arrange => "arrange",
            Self::FlowAcross => "flow_across",
            Self::FlowDown => "flow_down",
            Self::GroupSelection => "group_selection",
            Self::NextProblem => "next_problem",
            Self::PreviousProblem => "previous_problem",
            Self::GoTo(Area::Start) => "go_to_start",
            Self::GoTo(Area::Design) => "go_to_design",
            Self::GoTo(Area::Data) => "go_to_data",
            Self::GoTo(Area::Train) => "go_to_train",
            Self::GoTo(Area::Compare) => "go_to_compare",
            Self::GoTo(Area::Library) => "go_to_library",
            Self::ToggleArrangement => "toggle_arrangement",
            Self::OpenTryOut => "open_try_out",
            Self::OpenSettings => "open_settings",
            Self::OpenAbout => "open_about",
            Self::ChangeLimits => "change_limits",
            Self::OpenComponents => "open_components",
            Self::CreateBlock => "create_block",
            Self::CreateVariant => "create_variant",
            Self::OpenInExternalEditor => "open_in_external_editor",
            Self::CopyCommandLine => "copy_command_line",
            Self::ExportRun => "export_run",
            Self::StartSeedGroup => "start_seed_group",
            Self::ResumeSeedGroup => "resume_seed_group",
            Self::EvaluateRun => "evaluate_run",
            Self::ImportMedia => "import_media",
            Self::RemoveMediaLeftovers => "remove_media_leftovers",
            Self::TakeModel => "take_model",
            Self::TakeOverProject => "take_over_project",
            Self::SaveRecipe => "save_recipe",
            Self::RemoveRun => "remove_run",
        }
    }

    /// The action called `name` (see [`name`](Self::name)).
    pub fn from_name(name: &str) -> Option<ActionId> {
        Self::all().into_iter().find(|id| id.name() == name)
    }

    /// The title of the action, from the texts of [`action_texts`](crate::action_texts).
    pub fn title(self) -> Msg {
        Msg::new(format!("action_title.{}", self.name()))
    }

    /// Further words for the action, by which the search finds it too; from the same texts.
    pub fn words(self) -> Msg {
        Msg::new(format!("action_words.{}", self.name()))
    }
}
