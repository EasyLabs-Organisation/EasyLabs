//! The rules of saving, asking and leaving, tried over many sequences of events, each made
//! from a fixed seed, on a window with the real area Design (graphs in a store in memory
//! whose saves end one by one when the test says so) and a probe area beside it.
//!
//! The events are derived from the kinds of events of the machine of saving
//! ([`Kind::ALL`], through an exhaustive `match` in [`events_for`]): edit, undo, redo, start a
//! save, let the oldest save end with success or failure (at any later moment, also after
//! the next edit, after the project changed, while a second save waits), another program
//! writes the graph file, a result of background work changes the probe's document, close
//! the window, close the project, open the project with Ctrl+O, open another project from an
//! area (by folder, or as a made project the way a template does), an area closes the
//! question, ask about the free profile, answer each question in each way, and press a
//! shortcut while a question is open. A test fails if a kind of event never reached the
//! machine.
//!
//! After every event the test checks against a model of its own, which follows what is
//! truly in the store:
//!
//! - (a) the window says "saved" (not unsaved, no save running) only if the graph on screen
//!   is the graph on disk; it says "unsaved" exactly when the saves under way, if they work,
//!   would not put the state on screen on disk;
//! - (b) unsaved work never goes away (graph closed, project left, window closed) without
//!   the answer "close without saving" to a question shown for exactly that state; after
//!   the window closed, every save still held is let go, and the disk then holds what was
//!   on screen;
//! - (c) one question at a time, and one answer for each: an answer does what its question
//!   was about and nothing else; after "Keep working" the window does not close until the
//!   user asks again; a question about the free profile is answered for itself only;
//!   nothing passes a question on screen (a shortcut, a request of an area to run an action,
//!   to close the project, to open or to show one); closing the window while a question
//!   waits and work is unsaved asks no second question and changes no question: the
//!   question in front comes forward with the focus on its safe answer, and unless it asks
//!   about closing the window, the status bar names it. The focus may have been elsewhere
//!   before. A wish to leave that meets nothing unsaved while a save runs waits until no
//!   save runs any more, then asks if something is unsaved by then, else it is done;
//! - (d) the window never closes while a save runs;
//! - (e) no spinning: once only held saves run, the window comes to rest within a few
//!   frames, in which nothing reaches it. What a timer of the window starts is waited for, such
//!   as the check of a graph after the quiet moment behind an edit; such timers are few.

mod common;
mod design_support;

use common::{FixedFolder, PATIENCE, WIDE, harness_with, save_settings, scratch_folder, services};
use design_support::{MAIN, graph, input_block, linear_block, node};
use easylabs_gui::dialogs::{FreeProfileAskId, FreeProfileQuestion, FreeProfileReply};
use easylabs_gui::saving::{Kind, take_seen};
use easylabs_gui::{
    App, AreaContext, AreaView, Areas, DesignArea, DesignEvent, DesignSignals, MemoryGraphStore,
    SaveRequest, SaveState, ShellRequest, StoreCall, StoredGraph,
};
use easylabs_i18n::Language;
use easylabs_ir::{Graph, ParamValue, SafetyProfile};
use easylabs_learn::AppState as _;
use easylabs_workbench::{
    ActionId, Area, Core as _, CoreFailure, Dialog, Difficulty, FakeCore, LocalizedText,
    Navigation, NewProject, PaneKind, ProjectInfo, TaskContext, TemplateInfo,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The tasks that write what the user made; a held save keeps them running.
const SAVES: [&str; 3] = [
    "task.design_save",
    "task.save_settings",
    "task.save_learning",
];

thread_local! {
    /// How often closing behind a question was checked on this thread: behind the free
    /// profile question, behind a question about unsaved changes.
    static CHECKED_BEHIND: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// How many sequences each test plays.
const SEQUENCES: usize = 60;

/// How many events one sequence has.
const LENGTH: usize = 14;

/// Within how many frames without input the window must come to rest (a frame of the test
/// harness is a quarter of a second): the repaints that follow a change (an announcement, a
/// widget seen for the first time, the end of a check) end by then, a window that spins
/// does not.
const REST: usize = 8;

/// A next frame asked for this late or later is a timer, not spinning.
const TIMER: Duration = Duration::from_millis(100);

// ---------------------------------------------------------------------------------------
// The probe area.

#[derive(Debug, Default)]
struct ProbeLog {
    /// Its document: a number that grows with every change.
    content: u64,
    /// The number it saved last.
    saved: u64,
    /// A result of background work that changes the document, taken in the next update.
    background_change: bool,
    /// Requests to make in the next update.
    requests: Vec<ShellRequest>,
    /// A question about the free profile to ask in the next update.
    ask: bool,
    /// Closes the dialog of the question about unsaved changes in the next update, as an
    /// area may: it holds the state of the window.
    close_question: bool,
    asked: Vec<FreeProfileAskId>,
    replies: Vec<(FreeProfileAskId, bool)>,
    /// How often the project changed.
    project_changes: usize,
    /// The documents dropped unsaved when the project changed.
    dropped: Vec<u64>,
}

#[derive(Debug, Clone, Default)]
struct Probe(Arc<Mutex<ProbeLog>>);

impl Probe {
    fn get(&self) -> MutexGuard<'_, ProbeLog> {
        self.0.lock().unwrap()
    }
}

/// An area beside Design whose document changes by background work, which asks about the
/// free profile and which asks the window to leave the project, as areas do.
struct ProbeArea {
    probe: Probe,
}

impl AreaView for ProbeArea {
    fn area(&self) -> Area {
        Area::Data
    }

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        let (requests, ask, close_question) = {
            let mut log = self.probe.get();
            if std::mem::take(&mut log.background_change) {
                log.content += 1;
            }
            (
                std::mem::take(&mut log.requests),
                std::mem::take(&mut log.ask),
                std::mem::take(&mut log.close_question),
            )
        };
        if close_question {
            ctx.state.close_dialog(&Dialog::UnsavedChanges);
        }
        for request in requests {
            ctx.request(request);
        }
        if ask {
            let number = self.probe.get().asked.len();
            let id = ctx.ask_free_profile(FreeProfileQuestion {
                area: Area::Data,
                project: "Probe".to_owned(),
                recipe: format!("recipe {number}"),
                resume: None,
            });
            self.probe.get().asked.push(id);
        }
    }

    fn pane_ui(&mut self, _ui: &mut Ui, _pane: PaneKind, _ctx: &mut AreaContext<'_>) {}

    fn has_unsaved(&self) -> bool {
        let log = self.probe.get();
        log.content != log.saved
    }

    fn unsaved_mark(&self) -> u64 {
        self.probe.get().content
    }

    fn save_for_leaving(&mut self, _request: SaveRequest, _ctx: &mut AreaContext<'_>) -> SaveState {
        let mut log = self.probe.get();
        log.saved = log.content;
        SaveState::Saved
    }

    fn project_changed(&mut self, _ctx: &mut AreaContext<'_>) {
        let mut log = self.probe.get();
        log.project_changes += 1;
        if log.content != log.saved {
            let dropped = log.content;
            log.dropped.push(dropped);
        }
        // A new project: a new document.
        log.content = 0;
        log.saved = 0;
    }

    fn free_profile_answer(&mut self, reply: FreeProfileReply, _ctx: &mut AreaContext<'_>) {
        let id = reply.id();
        let confirmed = reply.into_confirmed();
        self.probe.get().replies.push((id, confirmed));
    }
}

// ---------------------------------------------------------------------------------------
// The events.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Edit,
    Undo,
    Redo,
    SaveStart,
    SaveEnds {
        works: bool,
    },
    OtherProgramWrites,
    BackgroundChange,
    CloseWindow,
    /// The keyboard focus leaves the question, then the window is asked to close.
    CloseWindowFocusElsewhere,
    CloseProject,
    OpenWithCtrlO,
    OpenOtherByFolder,
    OpenOtherAsMade,
    AskFreeProfile,
    AnswerSave,
    AnswerDiscard,
    AnswerKeepWorking,
    AnswerFree {
        allow: bool,
    },
    Shortcut(usize),
    /// An area closes the dialog of the question about unsaved changes.
    QuestionGone,
}

/// The events that bring events of `kind` to the machine of saving. The `match` has no
/// wildcard: a new kind does not compile until it is played here.
fn events_for(kind: Kind) -> Vec<Event> {
    match kind {
        // A graph is read when a project is shown.
        Kind::Read => vec![
            Event::OpenWithCtrlO,
            Event::OpenOtherAsMade,
            Event::OpenOtherByFolder,
        ],
        Kind::Shown => vec![Event::Edit, Event::Undo, Event::Redo],
        Kind::WriteStarted => vec![Event::SaveStart, Event::AnswerSave],
        Kind::WriteEnded => vec![
            Event::SaveEnds { works: true },
            Event::SaveEnds { works: false },
        ],
        Kind::Closed => vec![Event::CloseProject, Event::OpenOtherAsMade],
        Kind::Wish => vec![
            Event::CloseProject,
            Event::OpenWithCtrlO,
            Event::OpenOtherAsMade,
        ],
        Kind::CloseRequested => vec![Event::CloseWindow, Event::CloseWindowFocusElsewhere],
        Kind::Answer => vec![
            Event::AnswerSave,
            Event::AnswerDiscard,
            Event::AnswerKeepWorking,
        ],
        Kind::QuestionGone => vec![Event::QuestionGone],
        Kind::Asked => vec![Event::AnswerSave],
        Kind::Opened => vec![Event::OpenWithCtrlO, Event::OpenOtherByFolder],
        // Opening after "Close without saving" starts the task that brings the project.
        Kind::OpeningStarted => vec![Event::OpenWithCtrlO, Event::AnswerDiscard],
        Kind::Tick => vec![Event::BackgroundChange],
    }
}

/// What happens around the machine without being one of its events.
const AROUND: [Event; 5] = [
    Event::OtherProgramWrites,
    Event::AskFreeProfile,
    Event::AnswerFree { allow: true },
    Event::AnswerFree { allow: false },
    Event::Shortcut(0),
];

/// Every event the test plays: those of every kind of event of the machine, and those
/// around it.
fn alphabet() -> Vec<Event> {
    let mut events: Vec<Event> = Kind::ALL.iter().copied().flat_map(events_for).collect();
    events.extend(AROUND);
    events.extend((1..SHORTCUTS.len()).map(Event::Shortcut));
    let mut unique = Vec::new();
    for event in events {
        if !unique.contains(&event) {
            unique.push(event);
        }
    }
    unique
}

/// How often an event is offered among those that can happen, before the weight of a test.
fn base_weight(event: Event) -> usize {
    match event {
        Event::AnswerDiscard
        | Event::AnswerKeepWorking
        | Event::Edit
        | Event::SaveStart
        | Event::SaveEnds { works: true }
        | Event::CloseProject
        | Event::BackgroundChange
        | Event::CloseWindow => 2,
        _ => 1,
    }
}

/// The shortcuts tried while a question is open.
const SHORTCUTS: [(Modifiers, Key); 5] = [
    (Modifiers::CTRL, Key::O),
    (Modifiers::CTRL, Key::K),
    (Modifiers::CTRL, Key::Z),
    (Modifiers::CTRL, Key::Y),
    (Modifiers::CTRL, Key::S),
];

/// A wish to leave: what an answer to its question may do.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Wish {
    CloseWindow,
    CloseProject,
    Open(PathBuf),
}

/// What leaving did in one event.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Effect {
    WindowClosed,
    ProjectClosed,
    ProjectOpened(PathBuf),
}

impl Wish {
    fn allows(&self, effect: &Effect) -> bool {
        matches!(
            (self, effect),
            (Wish::CloseWindow, Effect::WindowClosed) | (Wish::CloseProject, Effect::ProjectClosed)
        ) || matches!((self, effect), (Wish::Open(a), Effect::ProjectOpened(b)) if a == b)
    }
}

/// What the user can lose: the graph on screen and the probe's document.
#[derive(Debug, Clone, PartialEq)]
struct Snapshot {
    graph: Option<Graph>,
    probe: u64,
}

/// A small generator of numbers from a seed (xorshift), so that every run is the same.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        usize::try_from(x % n as u64).unwrap()
    }
}

/// Ends the event with the message of a broken rule when `$cond` does not hold.
macro_rules! rule {
    ($cond:expr, $($message:tt)+) => {
        if !$cond {
            return Err(format!($($message)+));
        }
    };
}

/// Ends the event with the message of a broken rule when the two differ.
macro_rules! rule_eq {
    ($left:expr, $right:expr, $($message:tt)+) => {
        rule!($left == $right, $($message)+)
    };
}

// ---------------------------------------------------------------------------------------
// The window and the model.

struct World {
    harness: Harness<'static, App>,
    store: MemoryGraphStore,
    signals: DesignSignals,
    probe: Probe,
    a: PathBuf,
    b: PathBuf,
    info_b: ProjectInfo,
    /// The window asked to close itself in the last frame: eframe brings that request in
    /// the next frame.
    close_next: bool,
    closed: bool,
    /// The graph the program wrote or read last, per project.
    disk: BTreeMap<PathBuf, Graph>,
    /// The states of the graph on screen as the rule names them: a new edit is a new state,
    /// undo and redo go back and forth between known ones. `base` is the state nothing can
    /// be undone from; every state has a number of its own.
    done: Vec<u64>,
    undone: Vec<u64>,
    base: u64,
    next_state: u64,
    /// The state on disk per project, as the program wrote or read it.
    disk_state: BTreeMap<PathBuf, u64>,
    /// The saves under way, oldest first, with the project and the state each writes.
    pending: std::collections::VecDeque<(PathBuf, u64)>,
    /// The question about unsaved changes as the user saw it appear: what it is about and
    /// the state it was shown for.
    question: Option<(Wish, Snapshot)>,
    /// The answer "Save" or "Close without saving" given to a question about this wish,
    /// whose effect may come.
    armed: Option<Wish>,
    /// A wish that met nothing unsaved while a save ran: it waits until no save runs any
    /// more, then asks if something is unsaved by then, else its effect comes.
    deferred: Option<Wish>,
    /// The state the answer "Close without saving" was given for.
    consent: Option<Snapshot>,
    kept_working: bool,
    external: u64,
    story: Vec<String>,
}

fn text(en: &str, de: &str) -> LocalizedText {
    LocalizedText {
        en: en.to_owned(),
        de: de.to_owned(),
    }
}

fn one_layer() -> Graph {
    graph(
        "model",
        vec![node(
            "lin_1",
            "std.linear",
            &[],
            &[("dim", ParamValue::Int(4))],
        )],
    )
}

fn create(core: &FakeCore, folder: &Path, name: &str) {
    let request = NewProject {
        template: "tiny".to_owned(),
        folder: folder.to_owned(),
        name: name.to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    core.create_project(&request, &TaskContext::detached())
        .unwrap();
}

impl World {
    fn new(test: &str) -> Self {
        let scratch = scratch_folder(test);
        save_settings(&scratch, |all| {
            all.language = Some(Language::En);
            all.workspace.navigation = Navigation::TopBar;
        });
        let start = one_layer();
        let core = Arc::new(
            FakeCore::builder()
                .template(TemplateInfo {
                    id: "tiny".to_owned(),
                    title: text("Tiny network", "Kleines Netz"),
                    summary: text("Learns a pattern.", "Lernt ein Muster."),
                    explanation: text("A small example.", "Ein kleines Beispiel."),
                    own_text: false,
                    difficulty: Difficulty::Beginner,
                })
                .graph(MAIN, start.clone())
                .block(input_block())
                .block(linear_block())
                .build(),
        );
        let a = scratch.join("project-a");
        let b = scratch.join("project-b");
        create(&core, &a, "Alpha");
        create(&core, &b, "Beta");
        let info_b = core.open_project(&b).unwrap();
        let store = MemoryGraphStore::new()
            .with_graph(&a, MAIN, start.clone(), None)
            .with_graph(&b, MAIN, start.clone(), None);
        store.hold(StoreCall::Save);
        let signals = DesignSignals::default();
        let probe = Probe::default();
        let design = DesignArea::with_store(Arc::new(store.clone())).with_signals(signals.clone());
        let areas = Areas::standard()
            .with(Box::new(design))
            .with(Box::new(ProbeArea {
                probe: probe.clone(),
            }));
        let core: Arc<FakeCore> = core;
        let services =
            services(Arc::clone(&core), &scratch).with_files(Arc::new(FixedFolder(a.clone())));
        let harness = harness_with(services, areas, WIDE);
        let mut world = Self {
            harness,
            store,
            signals,
            probe,
            a,
            b,
            info_b,
            close_next: false,
            closed: false,
            disk: BTreeMap::new(),
            done: Vec::new(),
            undone: Vec::new(),
            base: 0,
            next_state: 1,
            disk_state: BTreeMap::new(),
            pending: std::collections::VecDeque::new(),
            question: None,
            armed: None,
            deferred: None,
            consent: None,
            kept_working: false,
            external: 0,
            story: Vec::new(),
        };
        world.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
        world.settle();
        world
            .harness
            .key_press_modifiers(Modifiers::CTRL, Key::Num2);
        world.settle();
        world.take_design_events();
        assert!(
            world.graph().is_some(),
            "the graph of the first project opens"
        );
        world
    }

    fn app(&self) -> &App {
        self.harness.state()
    }

    fn project(&self) -> Option<PathBuf> {
        self.app()
            .state()
            .project
            .as_ref()
            .map(|project| project.info.folder.clone())
    }

    fn graph(&self) -> Option<Graph> {
        self.signals.facts().current_graph().cloned()
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            graph: self.graph(),
            probe: self.probe.get().content,
        }
    }

    fn dialog(&self, dialog: &Dialog) -> bool {
        self.app().state().dialogs.contains(dialog)
    }

    fn asking_unsaved(&self) -> bool {
        self.dialog(&Dialog::UnsavedChanges)
    }

    fn asking_free(&self) -> bool {
        self.dialog(&Dialog::ConfirmFreeProfile)
    }

    fn unsaved_flag(&self) -> bool {
        self.app()
            .state()
            .project
            .as_ref()
            .is_some_and(|project| project.unsaved)
    }

    fn saving(&self) -> bool {
        self.app()
            .running_tasks()
            .iter()
            .any(|task| task == "task.design_save")
    }

    /// One frame, with the request to close that eframe would bring.
    fn frame(&mut self) {
        let closing = std::mem::take(&mut self.close_next);
        if closing {
            self.push_close();
        }
        let had_request = closing || self.close_requested_in_input();
        self.harness.step();
        let commands = self
            .harness
            .output()
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|viewport| viewport.commands.clone())
            .unwrap_or_default();
        self.close_next = commands.contains(&ViewportCommand::Close);
        if had_request && !commands.contains(&ViewportCommand::CancelClose) {
            self.closed = true;
        }
    }

    fn push_close(&mut self) {
        self.harness
            .input_mut()
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .events
            .push(ViewportEvent::Close);
    }

    fn close_requested_in_input(&mut self) -> bool {
        self.harness
            .input_mut()
            .viewports
            .get(&ViewportId::ROOT)
            .is_some_and(|viewport| viewport.events.contains(&ViewportEvent::Close))
    }

    /// Whether only held saves keep the window busy.
    fn quiet(&self) -> bool {
        let running = self.app().running_tasks();
        let only_saves = running.iter().all(|task| SAVES.contains(&task.as_str()));
        let held = !self.saving() || self.store.held(StoreCall::Save) > 0;
        only_saves && held && !self.close_next
    }

    /// Frames until nothing but held saves runs, twice in a row.
    #[track_caller]
    fn settle(&mut self) {
        let started = Instant::now();
        let mut calm = 0;
        while calm < 3 {
            self.frame();
            if self.closed {
                return;
            }
            calm = if self.quiet() { calm + 1 } else { 0 };
            assert!(
                started.elapsed() < PATIENCE,
                "the window did not settle:\n{}",
                self.story.join("\n")
            );
            if calm == 0 {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    fn fresh_state(&mut self) -> u64 {
        self.next_state += 1;
        self.next_state
    }

    /// Whether nothing is unsaved by the rule: the graph on screen is the state on disk
    /// (or no graph is open) and the probe saved its document.
    fn nothing_unsaved(&self) -> bool {
        let graph_saved = match (self.project(), self.graph()) {
            (Some(folder), Some(_)) => self.disk_state.get(&folder) == Some(&self.current_state()),
            _ => true,
        };
        let log = self.probe.get();
        graph_saved && log.content == log.saved
    }

    fn current_state(&self) -> u64 {
        self.done.last().copied().unwrap_or(self.base)
    }

    /// The saves that started or ended so far, together: an end moves one from the first
    /// count to the second.
    fn saves_seen(&self) -> usize {
        let running = self
            .app()
            .running_tasks()
            .iter()
            .filter(|task| *task == "task.design_save")
            .count();
        self.store.ended(StoreCall::Save) + running
    }

    /// Follows the history of the graph on screen after `event` changed it from `shown`.
    fn follow_states(&mut self, event: Event, shown: Option<&Graph>) {
        if self.graph().as_ref() == shown {
            return;
        }
        match event {
            Event::Undo | Event::Shortcut(2) => {
                if let Some(state) = self.done.pop() {
                    self.undone.push(state);
                }
            }
            Event::Redo | Event::Shortcut(3) => {
                if let Some(state) = self.undone.pop() {
                    self.done.push(state);
                }
            }
            _ => {
                let state = self.fresh_state();
                self.done.push(state);
                self.undone.clear();
            }
        }
    }

    fn take_design_events(&mut self) -> Vec<DesignEvent> {
        let events = self.signals.drain();
        if events
            .iter()
            .any(|event| matches!(event, DesignEvent::GraphOpened { .. }))
            && let Some(folder) = self.project()
            && let Some(stored) = self.store.stored(&folder, MAIN)
        {
            // What was read is what the program knows of the disk, and a fresh history.
            self.disk.insert(folder.clone(), stored.graph);
            self.base = self.fresh_state();
            self.done.clear();
            self.undone.clear();
            self.disk_state.insert(folder, self.base);
        }
        events
    }

    fn click(&mut self, label: &str) -> bool {
        let found = self
            .harness
            .query_all_by_role_and_label(Role::Button, label)
            .next()
            .is_some();
        if found {
            self.harness
                .query_all_by_role_and_label(Role::Button, label)
                .next()
                .unwrap()
                .click();
        }
        found
    }

    fn request(&self, request: ShellRequest) {
        self.probe.get().requests.push(request);
    }

    /// Whether `event` can happen now.
    fn possible(&self, event: Event) -> bool {
        let unsaved = self.asking_unsaved();
        let free = self.asking_free();
        let question = unsaved || free;
        let project = self.project().is_some();
        let graph = self.graph().is_some();
        match event {
            Event::AnswerSave
            | Event::AnswerDiscard
            | Event::AnswerKeepWorking
            | Event::QuestionGone => unsaved,
            Event::AnswerFree { .. } => free,
            Event::Shortcut(_) | Event::CloseWindowFocusElsewhere => question,
            Event::Undo | Event::Redo | Event::OpenWithCtrlO => !question,
            Event::Edit | Event::SaveStart => !question && graph,
            Event::SaveEnds { .. } => self.saving(),
            // A question about the free profile may come while another question is open:
            // it waits in line.
            Event::AskFreeProfile | Event::OtherProgramWrites | Event::CloseProject => project,
            Event::BackgroundChange
            | Event::CloseWindow
            | Event::OpenOtherByFolder
            | Event::OpenOtherAsMade => true,
        }
    }

    /// The events that can happen now, each as often as it is offered.
    fn choices(&self) -> Vec<Event> {
        alphabet()
            .into_iter()
            .filter(|event| self.possible(*event))
            .flat_map(|event| std::iter::repeat_n(event, base_weight(event)))
            .collect()
    }

    /// The wish an event makes, if it is one.
    fn wish_of(&self, event: Event) -> Option<Wish> {
        match event {
            Event::CloseWindow | Event::CloseWindowFocusElsewhere => Some(Wish::CloseWindow),
            Event::CloseProject => Some(Wish::CloseProject),
            Event::OpenWithCtrlO => Some(Wish::Open(self.a.clone())),
            Event::OpenOtherByFolder | Event::OpenOtherAsMade => Some(Wish::Open(self.b.clone())),
            _ => None,
        }
    }

    /// Does `event` and checks every rule after it.
    fn play(&mut self, event: Event) -> Result<(), String> {
        self.story.push(format!("{event:?}"));
        let before = self.snapshot();
        let saves_seen_before = self.saves_seen();
        let nothing_unsaved_before = self.nothing_unsaved();
        let project_before = self.project();
        let changes_before = self.probe.get().project_changes;
        let dropped_before = self.probe.get().dropped.len();
        let probe_unsaved_before = {
            let log = self.probe.get();
            log.content != log.saved
        };
        let replies_before = self.probe.get().replies.len();
        let dialogs_before = self.app().state().dialogs.clone();
        let saves_before = self.store.calls(StoreCall::Save) + usize::from(self.saving());
        let unsaved_question_before = self.question.clone();
        let asking_before = (self.asking_unsaved(), self.asking_free());
        let free_head = {
            let log = self.probe.get();
            log.asked.get(log.replies.len()).copied()
        };

        match event {
            Event::Edit => {
                if !self.click("Insert Linear") {
                    self.story.push("  (no button to insert)".to_owned());
                }
            }
            Event::Undo => self.harness.key_press_modifiers(Modifiers::CTRL, Key::Z),
            Event::Redo => self.harness.key_press_modifiers(Modifiers::CTRL, Key::Y),
            Event::SaveStart => self.harness.key_press_modifiers(Modifiers::CTRL, Key::S),
            Event::SaveEnds { works } => {
                let ended = self.store.ended(StoreCall::Save);
                let stored_before =
                    [self.a.clone(), self.b.clone()].map(|folder| self.store.stored(&folder, MAIN));
                let failure = (!works).then(|| CoreFailure::other("EL-TEST-001", "disk full"));
                self.store.let_one_go(StoreCall::Save, failure);
                let started = Instant::now();
                while self.store.ended(StoreCall::Save) == ended {
                    std::thread::sleep(Duration::from_millis(1));
                    assert!(started.elapsed() < PATIENCE, "a save ends");
                }
                if let Some((folder, state)) = self.pending.pop_front()
                    && works
                {
                    self.disk_state.insert(folder, state);
                }
                for (folder, earlier) in [self.a.clone(), self.b.clone()]
                    .into_iter()
                    .zip(stored_before)
                {
                    let now = self.store.stored(&folder, MAIN);
                    if now != earlier
                        && let Some(now) = now
                    {
                        self.disk.insert(folder, now.graph);
                    }
                }
            }
            Event::OtherProgramWrites => {
                if let Some(folder) = self.project()
                    && let Some(mut stored) = self.store.stored(&folder, MAIN)
                {
                    self.external += 1;
                    stored.graph.name = format!("external_{}", self.external);
                    self.store.put(
                        &folder,
                        MAIN,
                        StoredGraph {
                            graph: stored.graph,
                            layout: stored.layout,
                        },
                    );
                }
            }
            Event::BackgroundChange => self.probe.get().background_change = true,
            Event::CloseWindow => {
                self.kept_working = false;
                self.push_close();
            }
            Event::CloseWindowFocusElsewhere => {
                self.kept_working = false;
                self.harness
                    .ctx
                    .memory_mut(|memory| memory.request_focus(egui::Id::unique("elsewhere")));
                self.push_close();
            }
            Event::CloseProject => self.request(ShellRequest::Run(ActionId::CloseProject)),
            Event::OpenWithCtrlO => self.harness.key_press_modifiers(Modifiers::CTRL, Key::O),
            Event::OpenOtherByFolder => self.request(ShellRequest::OpenProjectAt(self.b.clone())),
            Event::OpenOtherAsMade => {
                self.request(ShellRequest::ProjectOpened(Box::new(self.info_b.clone())));
            }
            Event::AskFreeProfile => self.probe.get().ask = true,
            Event::AnswerSave => {
                assert!(self.click("Save and close"), "the question has its buttons");
            }
            Event::AnswerDiscard => {
                assert!(
                    self.click("Close without saving"),
                    "the question has its buttons"
                );
            }
            Event::AnswerKeepWorking => {
                assert!(self.click("Keep working"), "the question has its buttons");
            }
            Event::AnswerFree { allow } => {
                let label = if allow {
                    "Allow for this run"
                } else {
                    "Do not allow"
                };
                assert!(self.click(label), "the question has its buttons");
            }
            Event::Shortcut(index) => {
                let (modifiers, key) = SHORTCUTS[index];
                self.harness.key_press_modifiers(modifiers, key);
            }
            Event::QuestionGone => self.probe.get().close_question = true,
        }
        self.settle();

        // What the answers armed.
        match event {
            Event::AnswerKeepWorking | Event::QuestionGone => {
                self.armed = None;
                self.deferred = None;
                self.consent = None;
                self.kept_working = true;
            }
            Event::AnswerSave | Event::AnswerDiscard => {
                let (wish, shown) = unsaved_question_before
                    .clone()
                    .expect("a question was on screen");
                self.armed = Some(wish);
                if event == Event::AnswerDiscard {
                    self.consent = Some(shown);
                }
            }
            _ => {}
        }

        let events = self.take_design_events();
        if !events
            .iter()
            .any(|event| matches!(event, DesignEvent::GraphOpened { .. }))
        {
            self.follow_states(event, before.graph.as_ref());
        }
        let started = self.saves_seen().saturating_sub(saves_seen_before);
        if let Some(folder) = self.project() {
            for _ in 0..started {
                self.pending
                    .push_back((folder.clone(), self.current_state()));
            }
        }
        let project_after = self.project();
        let changes_after = self.probe.get().project_changes;
        let dropped_after = self.probe.get().dropped.len();

        // (c) closing behind a question that waits, with work unsaved, never closes; the rest
        // of the rule is checked once the question as the user sees it is known.
        let question_before = asking_before.0 || asking_before.1;
        let behind_a_question =
            matches!(event, Event::CloseWindow | Event::CloseWindowFocusElsewhere)
                && question_before
                && !nothing_unsaved_before;
        rule!(
            !(behind_a_question && self.closed),
            "(c) the window closed behind an open question with unsaved work\n{}",
            self.story.join("\n")
        );
        // (c) one question at a time.
        rule!(
            !(self.asking_unsaved() && self.asking_free()),
            "(c) two questions on screen at once\n{}",
            self.story.join("\n")
        );
        // (d) the window never closes while a save runs.
        if self.closed {
            rule!(
                !self.saving() && self.store.held(StoreCall::Save) == 0,
                "(d) the window closed while a save ran ({} held)\n{}",
                self.store.held(StoreCall::Save),
                self.story.join("\n")
            );
        }
        // (c) a request of an area does not pass a question on screen: nothing changes, and
        // the status bar names the question in front.
        let request = matches!(
            event,
            Event::CloseProject | Event::OpenOtherByFolder | Event::OpenOtherAsMade
        );
        if request && question_before && !self.closed {
            rule!(
                self.project() == project_before
                    && self.probe.get().project_changes == changes_before
                    && self.app().state().dialogs == dialogs_before,
                "(c) a request of an area passed a question on screen: dialogs {:?} -> {:?}\n{}",
                dialogs_before,
                self.app().state().dialogs,
                self.story.join("\n")
            );
            let name = front_name(asking_before, &unsaved_question_before);
            rule!(
                self.app()
                    .notices()
                    .iter()
                    .any(|notice| notice.starts_with("Answer ") && notice.contains(name)),
                "(c) a request behind a question, and the status bar does not name {name}: \
                 {:?}\n{}",
                self.app().notices(),
                self.story.join("\n")
            );
        }

        // The effects of leaving in this event.
        let mut effects = Vec::new();
        if self.closed {
            effects.push(Effect::WindowClosed);
        }
        if project_before.is_some() && project_after.is_none() {
            effects.push(Effect::ProjectClosed);
        }
        if changes_after > changes_before
            && let Some(folder) = &project_after
        {
            effects.push(Effect::ProjectOpened(folder.clone()));
        }

        // (c) every effect comes from the event itself, or from the answer to a question
        // about exactly that. Closing the window acts itself when no question about unsaved
        // changes was open, or when nothing was unsaved (then it loses nothing); any other
        // event acts itself only when no question at all was on screen.
        let acts_itself = match event {
            Event::CloseWindow | Event::CloseWindowFocusElsewhere => {
                unsaved_question_before.is_none() || nothing_unsaved_before
            }
            _ => !question_before,
        };
        let own = acts_itself.then(|| self.wish_of(event)).flatten();
        let closing = matches!(event, Event::CloseWindow | Event::CloseWindowFocusElsewhere);
        if !question_before && self.wish_of(event).is_some() {
            // A wish that reaches the window with no question on screen ends every earlier
            // way of leaving; only closing the window keeps an answer to drop the changes,
            // which it carries out once the saves under way have ended.
            self.armed = None;
            self.deferred = None;
            if !closing {
                self.consent = None;
            }
        }
        for effect in &effects {
            // (c) first: after "Keep working", no way to close may go on.
            rule!(
                !(*effect == Effect::WindowClosed && self.kept_working),
                "(c) the window closed after \"Keep working\"\n{}",
                self.story.join("\n")
            );
            let by_event = own.as_ref().is_some_and(|wish| wish.allows(effect));
            let by_answer = self.armed.as_ref().is_some_and(|wish| wish.allows(effect));
            let by_wait = self
                .deferred
                .as_ref()
                .is_some_and(|wish| wish.allows(effect));
            rule!(
                by_event || by_answer || by_wait,
                "(c) {effect:?} happened, but no answer and no event asked for it \
                 (armed: {:?}, waiting: {:?})\n{}",
                self.armed,
                self.deferred,
                self.story.join("\n")
            );
        }
        // A wish that met nothing unsaved while a save ran waits for the saves to end.
        if effects.is_empty()
            && !question_before
            && !self.asking_unsaved()
            && (self.saving() || self.store.held(StoreCall::Save) > 0)
            && let Some(wish) = self.wish_of(event)
        {
            self.deferred = Some(wish);
        }

        // (b) what was lost, and whether the user dropped exactly that. A closed window
        // loses what is on screen when it closes; a project left loses what was on screen
        // before.
        let (gone, folder_gone, probe_unsaved) = if self.closed {
            let unsaved = {
                let log = self.probe.get();
                log.content != log.saved
            };
            (self.snapshot(), project_after.clone(), unsaved)
        } else {
            (before.clone(), project_before.clone(), probe_unsaved_before)
        };
        let graph_closed = events
            .iter()
            .any(|event| matches!(event, DesignEvent::GraphClosed));
        let mut lost = false;
        // A save of the graph that still runs may put another state on disk later: what is
        // shown counts as kept only if it is on disk and nothing of it is still written.
        if (graph_closed || self.closed)
            && let (Some(folder), Some(shown)) = (&folder_gone, &gone.graph)
            && (self.disk.get(folder) != Some(shown)
                || self.pending.iter().any(|(pending, _)| pending == folder))
        {
            lost = true;
        }
        if dropped_after > dropped_before || self.closed && probe_unsaved {
            lost = true;
        }
        if lost {
            rule!(
                self.consent.as_ref() == Some(&gone),
                "(b) unsaved work went away without \"Close without saving\" for exactly \
                 it: lost {gone:?}, agreed {:?}\n{}",
                self.consent,
                self.story.join("\n")
            );
        }
        if !effects.is_empty() {
            self.armed = None;
            self.deferred = None;
            self.consent = None;
            if effects.contains(&Effect::WindowClosed) {
                return Ok(());
            }
        }

        // (c) a shortcut while a question is open does nothing.
        if let Event::Shortcut(_) = event {
            let saves_after = self.store.calls(StoreCall::Save) + usize::from(self.saving());
            rule!(
                self.app().state().dialogs == dialogs_before
                    && self.project() == project_before
                    && self.snapshot() == before
                    && saves_after == saves_before,
                "(c) a shortcut acted behind an open question: dialogs {:?} -> {:?}\n{}",
                dialogs_before,
                self.app().state().dialogs,
                self.story.join("\n")
            );
        }

        // (c) the answers about the free profile, each for its own question, in turn.
        {
            let log = self.probe.get();
            for (index, (id, allowed)) in log.replies.iter().enumerate().skip(replies_before) {
                rule_eq!(
                    Some(id),
                    log.asked.get(index),
                    "(c) an answer about the free profile reached another question\n{}",
                    self.story.join("\n")
                );
                let clicked = event == Event::AnswerFree { allow: true }
                    && index == replies_before
                    && free_head == Some(*id);
                rule!(
                    !*allowed || clicked,
                    "(c) the free profile was allowed without that click\n{}",
                    self.story.join("\n")
                );
            }
        }

        // The question as the user sees it: a new one, or the same one asked again.
        if self.asking_unsaved() {
            let shown_again = matches!(event, Event::AnswerSave | Event::AnswerDiscard);
            if self.question.is_none() || shown_again {
                let wish = if shown_again {
                    unsaved_question_before.clone().map(|(wish, _)| wish)
                } else if !question_before && self.wish_of(event).is_some() {
                    self.wish_of(event)
                } else {
                    // A question that comes by itself is about the wish that waited for the
                    // saves, or about the one an answer started.
                    self.deferred.take().or_else(|| self.armed.clone())
                };
                // A question nobody asked for counts as about nothing: no answer may lead
                // anywhere then.
                let wish = wish.unwrap_or(Wish::Open(PathBuf::from("nowhere")));
                self.question = Some((wish, self.snapshot()));
                if shown_again {
                    self.armed = None;
                    self.consent = None;
                }
            }
        } else {
            self.question = None;
        }

        // (a) "unsaved" is said exactly when the saves under way, if they work, would not put
        // the state on screen on disk (the last of them writes what the disk will hold);
        // "saved" (not unsaved, no save running) is never said of a graph that differs from
        // the one on disk.
        if let (Some(folder), Some(shown)) = (self.project(), self.graph()) {
            let current = self.current_state();
            let outlook = self
                .pending
                .iter()
                .rev()
                .find(|(pending, _)| *pending == folder)
                .map(|(_, state)| *state)
                .or_else(|| self.disk_state.get(&folder).copied());
            let differs = outlook != Some(current);
            rule_eq!(
                self.unsaved_flag(),
                differs,
                "(a) the window says unsaved = {}, but the saves under way {} the state on \
                 screen on disk\n{}",
                self.unsaved_flag(),
                if differs { "do not put" } else { "put" },
                self.story.join("\n")
            );
            if !self.unsaved_flag() && !self.saving() {
                rule!(
                    self.disk.get(&folder) == Some(&shown)
                        && self.disk_state.get(&folder) == Some(&current),
                    "(a) the window says saved, but the graph on screen differs from the one \
                     on disk\n{}",
                    self.story.join("\n")
                );
            }
        }

        // (c) no second question, no question changed, the question in front comes forward
        // and is named.
        if behind_a_question {
            self.behind_a_question(asking_before, &dialogs_before, &unsaved_question_before)?;
        }

        // (e) once only held saves run, the window comes to rest within a few frames: one
        // asks for no next frame sooner than a timer would (the end of a save wakes the
        // window). A window that asks for the next frame at once in every frame while it
        // waits breaks the rule, and so does one whose short timers never end.
        let mut causes = Vec::new();
        let (mut hurried, mut timers) = (0, 0);
        let mut rested = false;
        let started = Instant::now();
        while hurried < REST && timers < REST && started.elapsed() < PATIENCE {
            self.frame();
            let delay = self
                .harness
                .output()
                .viewport_output
                .get(&ViewportId::ROOT)
                .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
            if self.closed || (delay >= TIMER && self.quiet()) {
                rested = true;
                break;
            }
            causes = self.harness.ctx.repaint_causes();
            if !self.quiet() {
                std::thread::sleep(Duration::from_millis(2));
            } else if delay.is_zero() {
                hurried += 1;
            } else {
                timers += 1;
                hurried = 0;
                std::thread::sleep(delay);
            }
        }
        rule!(
            rested,
            "(e) the window asks for the next frame at once in each of {REST} frames while \
             it waits: {causes:?}\n{}",
            self.story.join("\n")
        );
        Ok(())
    }

    /// Checks rule (e) after the window was asked to close while a question waited and
    /// work was unsaved: `asking` says which questions were on screen (unsaved changes,
    /// free profile).
    fn behind_a_question(
        &self,
        asking: (bool, bool),
        dialogs_before: &[Dialog],
        question_before: &Option<(Wish, Snapshot)>,
    ) -> Result<(), String> {
        rule_eq!(
            self.app().state().dialogs.as_slice(),
            dialogs_before,
            "(c) closing behind a question changed the questions on screen\n{}",
            self.story.join("\n")
        );
        rule_eq!(
            &self.question,
            question_before,
            "(c) closing behind a question changed the question about unsaved changes\n{}",
            self.story.join("\n")
        );
        CHECKED_BEHIND.with(|checked| {
            let (free, unsaved) = checked.get();
            checked.set(if asking.1 {
                (free + 1, unsaved)
            } else {
                (free, unsaved + 1)
            });
        });
        let (safe, name) = if asking.1 {
            (
                "Do not allow",
                Some("the question whether a run may use the profile “Free”"),
            )
        } else {
            let name = match question_before.as_ref().map(|(wish, _)| wish) {
                Some(Wish::CloseWindow) => None,
                Some(Wish::CloseProject) => {
                    Some("the question about unsaved changes before closing the project")
                }
                Some(Wish::Open(folder)) if folder != Path::new("nowhere") => {
                    Some("the question about unsaved changes before opening a project")
                }
                _ => Some("the question about unsaved changes"),
            };
            ("Keep working", name)
        };
        let focused = self
            .harness
            .query_all_by_role_and_label(Role::Button, safe)
            .any(|button| button.accesskit_node().is_focused());
        rule!(
            focused,
            "(c) the question in front did not get the focus on \"{safe}\"\n{}",
            self.story.join("\n")
        );
        if let Some(name) = name {
            rule!(
                self.app()
                    .notices()
                    .iter()
                    .any(|notice| notice.starts_with("Answer ") && notice.contains(name)),
                "(c) the status bar does not name {name}: {:?}\n{}",
                self.app().notices(),
                self.story.join("\n")
            );
        }
        Ok(())
    }
}

/// Plays `count` sequences of [`LENGTH`] events from `seed`. A sequence ends at its first
/// broken rule; at the end, every rule broken is reported with the first sequence that
/// broke it.
fn sequences(test: &str, seed: u64, count: usize, weight: fn(&Event) -> usize) {
    let mut dice = Dice(seed);
    let mut broken: BTreeMap<String, String> = BTreeMap::new();
    for number in 0..count {
        let mut world = World::new(test);
        world
            .story
            .push(format!("sequence {number} of seed {seed:#x}"));
        for _ in 0..LENGTH {
            let choices: Vec<Event> = world
                .choices()
                .into_iter()
                .flat_map(|event| std::iter::repeat_n(event, weight(&event)))
                .collect();
            if choices.is_empty() {
                break;
            }
            let event = choices[dice.below(choices.len())];
            if let Err(failure) = world.play(event) {
                let rule: String = failure.chars().take(24).collect();
                broken.entry(rule).or_insert(failure);
                break;
            }
            if world.closed {
                break;
            }
        }
        // Lets every held save end, so that no thread waits when the window goes.
        world.store.release(StoreCall::Save);
    }
    assert!(
        broken.is_empty(),
        "{} rules broken:\n\n{}",
        broken.len(),
        broken.into_values().collect::<Vec<_>>().join("\n\n")
    );
}

/// The name the status bar gives the question in front: `asking` says which questions were
/// on screen (unsaved changes, free profile), `question` what the one about unsaved changes
/// was asked for.
fn front_name(asking: (bool, bool), question: &Option<(Wish, Snapshot)>) -> &'static str {
    if !asking.0 {
        return "the question whether a run may use the profile “Free”";
    }
    match question.as_ref().map(|(wish, _)| wish) {
        Some(Wish::CloseWindow) => "the question about unsaved changes before closing the window",
        Some(Wish::CloseProject) => "the question about unsaved changes before closing the project",
        Some(Wish::Open(folder)) if folder != Path::new("nowhere") => {
            "the question about unsaved changes before opening a project"
        }
        _ => "the question about unsaved changes",
    }
}

/// Fails unless every kind of event of the machine of saving reached it on this thread
/// since the last call.
fn every_kind_was_played() {
    let seen = take_seen();
    println!("events that reached the machine: {seen:?}");
    let missing: Vec<Kind> = seen
        .into_iter()
        .filter(|(_, count)| *count == 0)
        .map(|(kind, _)| kind)
        .collect();
    assert!(
        missing.is_empty(),
        "kinds of events never played: {missing:?}"
    );
}

#[test]
fn every_kind_of_event_has_events_of_the_window() {
    let alphabet = alphabet();
    for kind in Kind::ALL {
        let events = events_for(*kind);
        assert!(!events.is_empty(), "no event plays {kind:?}");
        assert!(events.iter().all(|event| alphabet.contains(event)));
    }
}

/// Every event, each as often as [`World::choices`] offers it.
fn every(_: &Event) -> usize {
    1
}

/// The events about what is saved: editing, saving, saves that end, another program, and
/// reading the graph again by opening or closing the project.
fn about_saving(event: &Event) -> usize {
    usize::from(matches!(
        event,
        Event::Edit
            | Event::Undo
            | Event::Redo
            | Event::SaveStart
            | Event::SaveEnds { .. }
            | Event::OtherProgramWrites
            | Event::OpenWithCtrlO
            | Event::CloseProject
            | Event::AnswerSave
            | Event::AnswerDiscard
            | Event::AnswerKeepWorking
    ))
}

/// The events about closing the window: editing, saving, saves that end, the wish to close
/// and every answer; closing and the answers that lead on or back come more often, so that
/// long ways to close (asked again while a save runs) come up.
fn about_closing(event: &Event) -> usize {
    match event {
        Event::AnswerSave | Event::AnswerKeepWorking | Event::CloseWindow => 3,
        Event::Edit | Event::SaveStart | Event::SaveEnds { .. } | Event::AnswerDiscard => 1,
        _ => 0,
    }
}

/// Fails unless rule (e) was checked often behind both kinds of question on this thread.
fn behind_was_checked() {
    let (free, unsaved) = CHECKED_BEHIND.with(std::cell::Cell::get);
    println!("rule (e) checked {free} times behind the free profile, {unsaved} behind unsaved");
    assert!(
        free >= 10 && unsaved >= 10,
        "rule (e) was checked too rarely: {free} behind the free profile, {unsaved} behind \
         unsaved changes"
    );
}

/// The events around questions that wait: asking about the free profile, wishes that ask
/// about unsaved changes, changes that make work unsaved, and closing the window behind
/// them, with the focus on the question or elsewhere.
fn behind_questions(event: &Event) -> usize {
    match event {
        Event::CloseWindow | Event::CloseWindowFocusElsewhere | Event::AskFreeProfile => 3,
        Event::Edit | Event::CloseProject | Event::OpenWithCtrlO | Event::BackgroundChange => 2,
        Event::OpenOtherByFolder
        | Event::OpenOtherAsMade
        | Event::AnswerKeepWorking
        | Event::AnswerFree { .. }
        | Event::SaveStart
        | Event::SaveEnds { .. } => 1,
        _ => 0,
    }
}

#[test]
fn closing_behind_a_question_brings_it_forward() {
    sequences(
        "rules-behind-1",
        0x6A09_E667_F3BC_C908,
        SEQUENCES,
        behind_questions,
    );
    behind_was_checked();
}

#[test]
fn closing_behind_a_question_brings_it_forward_second_seed() {
    sequences(
        "rules-behind-2",
        0xBB67_AE85_84CA_A73B,
        SEQUENCES,
        behind_questions,
    );
    behind_was_checked();
}

#[test]
fn saved_is_said_exactly_when_screen_and_disk_agree() {
    sequences(
        "rules-saved-1",
        0x9E37_79B9_7F4A_7C15,
        SEQUENCES,
        about_saving,
    );
}

#[test]
fn saved_is_said_exactly_when_screen_and_disk_agree_second_seed() {
    sequences(
        "rules-saved-2",
        0xD1B5_4A32_D192_ED03,
        SEQUENCES,
        about_saving,
    );
}

#[test]
fn every_answer_belongs_to_one_question_and_one_state() {
    sequences("rules-asking-1", 0x2545_F491_4F6C_DD1D, SEQUENCES, every);
    every_kind_was_played();
}

#[test]
fn every_answer_belongs_to_one_question_and_one_state_second_seed() {
    sequences("rules-asking-2", 0x5851_F42D_4C95_7F2D, SEQUENCES, every);
    every_kind_was_played();
}

#[test]
fn keep_working_stops_every_way_to_close() {
    sequences(
        "rules-closing-1",
        0x1405_7B7E_F767_814F,
        3 * SEQUENCES,
        about_closing,
    );
}

#[test]
fn keep_working_stops_every_way_to_close_second_seed() {
    sequences(
        "rules-closing-2",
        0x8C8F_DB56_D0E3_A1E9,
        3 * SEQUENCES,
        about_closing,
    );
}
