//! The area Library: the open models and datasets and the components that can be added
//! after installation, loaded from their source with one click, and what this computer
//! holds.
//!
//! - **Models & data.** The library that ships with the program, as cards with kind,
//!   publisher, size, licence and state; the details of an entry say why it may not be
//!   released yet, and ask for the consent before anything is loaded. Loads show progress,
//!   can be stopped and go on later; loaded entries can be deleted. Opening the area reads
//!   only the disk; see the module `open_data`.
//! - **Components.** Offered only where a source of components is set. The catalog that
//!   ships with the program is shown at once, without network. "Download the catalog from the
//!   source" asks the source of the window for a newer one; nothing else ever reaches it
//!   until the person installs. Each entry shows its offer before the click: source with
//!   its real host, version, size, every file with its SHA-256 checksum, the licence, what
//!   is created on disk, and whether it fits this computer (fits, tight, does not fit,
//!   unknown, with the reason). The click binds the consent to exactly that offer.
//!   Update, repair and removal show first what happens to each file of the folder; files
//!   EasyLabs did not write stay.
//! - **Blocks.** The blocks the open project describes itself, with their state, their source
//!   and what a variant changed, beside the built-in ones, and the way to a new one; see the
//!   module `own_blocks`.
//! - **Computer.** The detection of processor, memory, graphics adapters with their
//!   interfaces and verdicts, accelerators such as NPUs, and the recommended device. What a
//!   run computes on is not chosen here but in its recipe, in the area Train.
//!
//! Every file operation and every call of the source runs in a background task. Text from
//! a catalog is not trusted: hidden characters are shown, addresses in full with their
//! host, and only web addresses are handed to the opener of the window.

mod change_view;
mod closing;
mod entry_actions;
mod entry_view;
mod error;
mod failure;
mod fit;
mod handle;
mod list_view;
mod machine_detail;
mod machine_reasons;
mod machine_settings;
mod machine_view;
mod numbers;
mod open_data;
mod own_blocks;
mod preview;
mod settings;
pub(crate) mod shown;
mod side_work;
mod take_model;
mod widgets;
mod words;
mod work;

pub use error::LibraryError;
pub(crate) use open_data::{has_models, library_folder, library_limits, ships_models};

use super::{AreaContext, AreaView};
use crate::UiTexts;
use crate::saving::RunQuestion;
use easylabs_components::FreeSpace;
use easylabs_devices::{DetectOptions, Inventory, detect_until, probes::isolated_probes};
use easylabs_ir::BlockId;
use easylabs_workbench::{
    ActionFacts, ActionId, Area, Arrangement, EasyLabsHome, PaneKind, TaskContext, TaskId,
    TaskRunner,
};
use egui::Ui;
use failure::Failure;
use preview::Preview;
use settings::LibrarySettings;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use work::{Machine, Running, Shelf, Turns};

/// Whether `text` may be handed to the opener of the window: a web address with a host,
/// without hidden characters or spaces. Every address the window opens passes this check.
pub(crate) fn may_open_address(text: &str) -> bool {
    shown::Address::may_open(text)
}

/// Finds what the computer holds.
pub trait Detector: Send + Sync {
    /// Runs the detection; every probe together may take at most `limit`. A probe that
    /// fails or runs out of time is recorded in the inventory, never fatal. Once `task` is
    /// cancelled it stops, leaves nothing running and gives `None`.
    fn detect(&self, limit: Duration, task: &TaskContext) -> Option<Inventory>;
}

/// The detection of `easylabs-devices` with the probes it ships for this system. Each graphics
/// interface is asked in a process of its own, so that a driver that crashes does not take the
/// window with it.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemDetector;

impl Detector for SystemDetector {
    fn detect(&self, limit: Duration, task: &TaskContext) -> Option<Inventory> {
        detect_until(
            isolated_probes(),
            &DetectOptions {
                probe_timeout: limit,
            },
            &|| task.is_cancelled(),
        )
    }
}

/// Which list the area shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    /// The open models and datasets of the library, loaded from their source.
    Models,
    /// The components of the catalog; shown only where a source of components is set.
    Components,
    /// The blocks of the open project and the built-in ones.
    Blocks,
    /// What this computer holds.
    Computer,
}

/// Which entries the list shows by state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StateFilter {
    All,
    Installed,
    Updates,
    NotInstalled,
    Damaged,
}

/// A device of the computer, as the list names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DeviceItem {
    Processor,
    Memory,
    Graphics(String),
    Accelerator(String),
}

/// What the person chooses and types in the area.
#[derive(Debug, Clone)]
pub(crate) struct ViewState {
    pub(crate) section: Section,
    pub(crate) query: String,
    /// The kinds of entry that are hidden.
    pub(crate) hidden: Vec<easylabs_components::Category>,
    pub(crate) state_filter: StateFilter,
    pub(crate) selected: Option<String>,
    pub(crate) device: Option<DeviceItem>,
    /// What had the keyboard when the computer was to be detected, or that was stopped, with it.
    /// It is gone by then, and the button that detects gets the keyboard once it is there again.
    pub(crate) detect_pressed: Option<egui::Id>,
    /// "Install although it does not fit", for the entry shown.
    pub(crate) allow_unsuitable: bool,
    /// "Install without knowing whether it fits", for the entry shown.
    pub(crate) allow_unknown: bool,
    /// The safety profile Free was chosen as bounds of catalogs and waits for "I
    /// understand"; until then the bounds stay as they are.
    pub(crate) wants_free: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            section: Section::Models,
            query: String::new(),
            hidden: Vec::new(),
            state_filter: StateFilter::All,
            selected: None,
            device: None,
            detect_pressed: None,
            allow_unsuitable: false,
            allow_unknown: false,
            wants_free: false,
        }
    }
}

/// The result of the last change of an entry, shown with that entry.
#[derive(Debug, Clone)]
pub(crate) enum Outcome {
    Installed(easylabs_components::Installed),
    Removed(easylabs_components::Removal),
    Verified(easylabs_components::Verified),
    Failed(Failure),
}

/// What the area asks for while it draws; done after the frame's drawing.
#[derive(Debug, Clone)]
pub(crate) enum Command {
    LoadCatalog,
    Install {
        offer: Box<easylabs_components::Offer>,
        name: String,
    },
    Preview {
        id: String,
        purpose: preview::Purpose,
    },
    DropPreview,
    Remove {
        id: String,
        name: String,
    },
    Verify {
        id: String,
        name: String,
    },
    Cancel(TaskId),
    Detect,
    Settings(LibrarySettings),
    OpenLink(String),
    DismissOutcome,
    /// The details of what was chosen in the list come to the front.
    ShowDetails,
    Reopen,
}

/// Everything the area holds between frames.
pub(crate) struct Library {
    detector: Arc<dyn Detector>,
    /// The runner of the first read only: it wakes the window a moment later, not at
    /// once, so that showing the area alone never asks for a frame right away.
    reader: Option<TaskRunner>,
    /// Held by one operation on the components at a time.
    turn_lock: Arc<Mutex<()>>,
    pub(crate) settings: LibrarySettings,
    pub(crate) settings_failure: Option<Failure>,
    pub(crate) shelf: Option<Shelf>,
    pub(crate) shelf_failure: Option<Failure>,
    pub(crate) machine: Option<Machine>,
    pub(crate) running: Vec<Running>,
    pub(crate) view: ViewState,
    pub(crate) outcome: Option<(String, Outcome)>,
    pub(crate) catalog_outcome: Option<Result<easylabs_components::CatalogUpdate, Failure>>,
    pub(crate) machine_failure: Option<Failure>,
    pub(crate) preview: Option<Preview>,
    /// The open models and datasets.
    pub(crate) models: open_data::Models,
    /// The blocks of the open project.
    own_blocks: own_blocks::OwnBlocks,
    commands: Vec<Command>,
    /// The question before the window closes while something is installed or loaded.
    closing: closing::Closing,
}

/// Which of the two panes of the area were drawn.
#[derive(Debug, Clone, Copy, Default)]
struct Drawn {
    list: bool,
    details: bool,
}

/// The view of the area Library.
pub struct LibraryArea {
    library: Library,
    /// How many blocks of the project can be used, for the header of the list.
    usable_blocks: String,
    /// The panes drawn so far in this frame.
    drawn: Drawn,
}

impl std::fmt::Debug for LibraryArea {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LibraryArea")
            .field("running", &self.library.running.len())
            .finish_non_exhaustive()
    }
}

impl Default for LibraryArea {
    /// The area with the detection of this system.
    fn default() -> Self {
        Self::new(Arc::new(SystemDetector))
    }
}

impl LibraryArea {
    /// The area, detecting the computer with `detector` when the person asks.
    pub fn new(detector: Arc<dyn Detector>) -> Self {
        Self {
            library: Library {
                detector,
                reader: None,
                turn_lock: Arc::new(Mutex::new(())),
                settings: LibrarySettings::default(),
                settings_failure: None,
                shelf: None,
                shelf_failure: None,
                machine: None,
                running: Vec::new(),
                view: ViewState::default(),
                outcome: None,
                catalog_outcome: None,
                machine_failure: None,
                preview: None,
                models: open_data::Models::default(),
                own_blocks: own_blocks::OwnBlocks::default(),
                commands: Vec::new(),
                closing: closing::Closing::default(),
            },
            usable_blocks: String::new(),
            drawn: Drawn::default(),
        }
    }

    /// The same area with `catalog` as the list of "Models & data" instead of the list
    /// that ships with the program; for tests, whose entries are small and invented.
    #[must_use]
    pub fn with_library_catalog(mut self, catalog: easylabs_components::LibraryCatalog) -> Self {
        self.library.models = open_data::Models::with_catalog(catalog);
        self
    }

    /// The file the area keeps its settings in, in the EasyLabs folder `home`.
    pub fn settings_file(home: &EasyLabsHome) -> PathBuf {
        LibrarySettings::path(home.root())
    }
}

impl Library {
    /// The turns of the background work, with `space` to measure the disk of the components.
    pub(crate) fn turns(&self, space: Arc<dyn FreeSpace>) -> Turns {
        Turns {
            lock: Arc::clone(&self.turn_lock),
            space,
        }
    }

    /// Whether a task of `kind` runs.
    pub(crate) fn runs(&self, test: impl Fn(&work::Kind) -> bool) -> bool {
        self.running.iter().any(|running| test(&running.kind))
    }

    /// Whether something short is being written or removed that closing would break off: the
    /// settings, the removal of an entry or of a model, a model taken into the project. An
    /// install and a load are not among them: they can take hours, so the window asks about
    /// them instead ([`closing`]).
    fn writes(&self) -> bool {
        self.runs(|kind| matches!(kind, work::Kind::Save | work::Kind::Remove { .. }))
            || self.models.deletes()
            || self.models.take.writes()
            || self.own_blocks.writes()
    }

    /// Whether the first read has not been started yet.
    fn needs_first_read(&self) -> bool {
        self.reader.is_none() && self.shelf.is_none() && self.shelf_failure.is_none()
    }

    /// Starts the first read, on a runner of its own that wakes the window through `ctx`.
    fn start_first_read(
        &mut self,
        ctx: &egui::Context,
        home: EasyLabsHome,
        space: Arc<dyn FreeSpace>,
    ) {
        let waker_ctx = ctx.clone();
        // A wake a moment later still draws the result promptly.
        let waker: easylabs_workbench::Waker =
            Arc::new(move || waker_ctx.request_repaint_after(Duration::from_millis(1)));
        match TaskRunner::new(waker, 1) {
            Ok(reader) => {
                let running = work::spawn_open(&reader, home, self.turns(space));
                self.running.push(running);
                self.reader = Some(reader);
            }
            Err(error) => {
                self.shelf_failure = Some(Failure::Task(error.into()));
            }
        }
    }
}

impl AreaView for LibraryArea {
    fn area(&self) -> Area {
        Area::Library
    }

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        handle::poll(&mut self.library, ctx);
        self.library.models.poll(ctx);
        self.library.own_blocks.poll(ctx);
        self.usable_blocks = words::Words::new(ctx.texts)
            .map(|words| own_blocks::status(ctx.blocks, &words))
            .unwrap_or_default();
    }

    fn pane_status(&self, pane: PaneKind, texts: &UiTexts) -> String {
        match (pane, words::Words::new(texts)) {
            (PaneKind::BlockList, Ok(words)) => match self.library.view.section {
                Section::Models => open_data::status(&self.library.models, &words),
                Section::Blocks => self.usable_blocks.clone(),
                _ => list_view::status(&self.library, &words),
            },
            _ => String::new(),
        }
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        match pane {
            PaneKind::BlockList => self.drawn.list = true,
            PaneKind::BlockDetail => self.drawn.details = true,
            _ => {}
        }
        let library = &mut self.library;
        if library.needs_first_read() {
            library.start_first_read(
                ui.ctx(),
                ctx.services.home.clone(),
                Arc::clone(&ctx.services.library.space),
            );
        }
        if library.models.needs_open() {
            // The first read of the library runs on the same quiet runner as that of the
            // components; it reads the disk and sends nothing.
            let home = ctx.services.home.clone();
            let network = ctx.services.library.clone();
            match &library.reader {
                Some(reader) => library.models.start_open(reader, home, network),
                None => library.models.start_open(ctx.tasks, home, network),
            }
        }
        let words = match words::Words::new(ctx.texts) {
            Ok(words) => words,
            Err(error) => {
                ui.label(format!("{}: {error}", error.code()));
                return;
            }
        };
        // Every text of the area wraps, buttons and boxes too, so that the largest size in a
        // narrow window cuts nothing off at the side.
        library.models.view.expert = ctx.state.arrangement == Arrangement::Expert;
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        let mut commands = std::mem::take(&mut library.commands);
        let mut actions = Vec::new();
        let mut block_actions = Vec::new();
        match pane {
            PaneKind::BlockList => {
                let asked = (&mut actions, &mut block_actions);
                list_view::show(ui, library, &words, &mut commands, asked, ctx);
            }
            PaneKind::BlockDetail => match library.view.section {
                Section::Models => {
                    open_data::show_detail(ui, &mut library.models, &words, &mut actions);
                }
                Section::Components => entry_view::show(ui, library, &words, &mut commands),
                Section::Blocks => {
                    let own = &mut library.own_blocks;
                    let mut details = egui::ScrollArea::vertical()
                        .id_salt("easylabs.library.blocks")
                        .auto_shrink([false, false]);
                    if own.starts_at_top() {
                        details = details.vertical_scroll_offset(0.0);
                    }
                    details.show(ui, |ui| {
                        own_blocks::show_detail(ui, own, &words, ctx, &mut block_actions);
                    });
                }
                Section::Computer => machine_view::show(ui, library, &words),
            },
            _ => {}
        }
        handle::run_commands(library, commands, ctx);
        library.models.run(actions, ctx);
        library.own_blocks.run(block_actions, ctx);
    }

    fn overlay_ui(&mut self, window: &egui::Context, ctx: &mut AreaContext<'_>) {
        // Every pane of the frame is drawn by now. Of two tabs only the one in front was.
        let drawn = std::mem::take(&mut self.drawn);
        let in_tabs = drawn.list != drawn.details;
        if drawn.list || drawn.details {
            self.library.own_blocks.in_tabs = in_tabs;
            let view = &mut self.library.models.view;
            if view.in_tabs != in_tabs {
                view.in_tabs = in_tabs;
                easylabs_egui_kit::fit::settle(
                    window,
                    "the library changed between two panes and tabs",
                );
            }
        }
        closing::question_ui(window, &mut self.library, ctx);
        if ctx.state.area == Area::Library {
            self.library.own_blocks.question_ui(window, ctx);
        } else {
            self.library.own_blocks.drop_question();
            // Whoever went elsewhere has the keyboard there.
            self.library.view.detect_pressed = None;
        }
    }

    fn holds_close(&self) -> bool {
        closing::holds_close(&self.library)
    }

    fn ask_before_closing(&mut self, _ctx: &mut AreaContext<'_>) {
        closing::ask(&mut self.library);
    }

    fn question(&self) -> Option<RunQuestion> {
        if closing::asks(&self.library) {
            return Some(RunQuestion::BreakOffLoads);
        }
        let new_block = self.library.own_blocks.asks();
        new_block.then_some(RunQuestion::NewBlock)
    }

    fn drop_question(&mut self) {
        self.library.own_blocks.drop_question();
    }

    fn is_saving(&self) -> bool {
        self.library.writes()
    }

    fn run_action(&mut self, action: ActionId, ctx: &mut AreaContext<'_>) -> bool {
        if action == ActionId::OpenComponents {
            // Only where the section is offered; otherwise the library shows what it showed.
            if ctx.services.components_published {
                self.library.view.section = Section::Components;
            }
            return true;
        }
        if action == ActionId::CreateBlock {
            self.library.view.section = Section::Blocks;
            self.library.own_blocks.ask_new(ctx);
            return true;
        }
        let models = &mut self.library.models;
        if action == ActionId::TakeModel
            && let Some(id) = models.view.selected.clone()
        {
            return take_model::take(models, &id, ctx);
        }
        false
    }

    fn facts(&self, facts: &mut ActionFacts) {
        self.library.models.take.facts(&self.library.models, facts);
    }

    fn project_changed(&mut self, _ctx: &mut AreaContext<'_>) {
        self.library.models.take.forget();
        self.library.own_blocks.forget();
    }

    fn show_block(&mut self, block: &BlockId, ctx: &mut AreaContext<'_>) {
        self.library.view.section = Section::Blocks;
        self.library.own_blocks.show_block(block, ctx);
    }

    fn blocks_not_read(&mut self, _ctx: &mut AreaContext<'_>) {
        self.library.own_blocks.not_read();
    }

    fn shows_own_blocks(&self) -> bool {
        self.library.view.section == Section::Blocks
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        handle::cancel(&mut self.library, task) || self.library.models.cancel(task)
    }
}
