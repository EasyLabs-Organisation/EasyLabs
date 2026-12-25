//! The level of the window: asking about unsaved changes, saving and waiting before
//! leaving, and dropping changes the user agreed to drop.

use super::{Kind, note};
use crate::dialogs::{FreeProfileAskId, UnsavedAnswer};
use crate::{GraphTarget, SaveRequest, SaveState};
use easylabs_workbench::{Area, ProjectInfo, TaskId};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// A way to leave the document: what waits for the question about unsaved changes, for a
/// save, or for writes under way.
#[derive(Debug, Clone, PartialEq)]
pub enum Pending {
    /// Close the window.
    CloseWindow,
    /// Close the project.
    CloseProject,
    /// Ask for a folder and open the project in it.
    OpenProject,
    /// Show this project, which an area made or a task opened. (Boxed: a project is large.)
    ProjectOpened(Box<ProjectInfo>),
    /// Show another graph of the project in place of the open one.
    ShowGraph(GraphTarget),
}

/// What a question about unsaved changes asks before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum About {
    /// Closing the window.
    CloseWindow,
    /// Closing the project.
    CloseProject,
    /// Opening a project.
    OpenProject,
    /// Showing another graph.
    ShowGraph,
}

impl Pending {
    /// What the question for this asks before.
    pub fn about(&self) -> About {
        match self {
            Self::CloseWindow => About::CloseWindow,
            Self::CloseProject => About::CloseProject,
            Self::OpenProject | Self::ProjectOpened(_) => About::OpenProject,
            Self::ShowGraph(_) => About::ShowGraph,
        }
    }
}

/// A question an area or the window frame draws itself: about work that goes on (runs, what
/// the library installs or loads, a project that is taken over), about something new, or about runs
/// that are to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunQuestion {
    /// Whether the runs that go on may be stopped so that the window closes; also while they
    /// are being stopped for that.
    BeforeClosing,
    /// Whether the run of the open project may be stopped so that the project closes.
    BeforeLeavingProject,
    /// Whether what the library installs or loads may be broken off so that the window closes.
    BreakOffLoads,
    /// Whether the take-over of an old project may be broken off so that the window closes.
    BreakOffTakeOver,
    /// Whether a run may use the free profile.
    FreeProfile,
    /// What a new project is to be called.
    NewProject,
    /// What a new block is to be called and what it is to do.
    NewBlock,
    /// Whether runs may be deleted; also while they are, and while the person reads why one of
    /// them stayed.
    RemoveRuns,
    /// Whether the older checkpoints of a run may be deleted; also while they are, and while the
    /// person reads why they stayed.
    FreeSpace,
}

/// A question on screen that waits for the user. Only one is on screen at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Waiting {
    /// The question for a path.
    Path,
    /// The first start.
    FirstStart,
    /// The question about the free profile.
    FreeProfile(FreeProfileAskId),
    /// The question whether the open project is approved, with its number; also while the
    /// approval is being written down.
    Approve(u64),
    /// A question that an area or the window frame draws itself.
    Run(RunQuestion),
    /// The question about unsaved changes.
    Unsaved(About),
}

impl Waiting {
    /// The key of the name of the question in the texts.
    pub fn name_key(self) -> &'static str {
        match self {
            Self::Path => "waiting.path",
            Self::FirstStart => "waiting.first_start",
            Self::FreeProfile(_) | Self::Run(RunQuestion::FreeProfile) => "waiting.free_profile",
            Self::Approve(_) => "waiting.approve",
            Self::Run(RunQuestion::BeforeClosing) => "waiting.runs_close_window",
            Self::Run(RunQuestion::BeforeLeavingProject) => "waiting.run_leave_project",
            Self::Run(RunQuestion::BreakOffLoads) => "waiting.loads_close_window",
            Self::Run(RunQuestion::BreakOffTakeOver) => "waiting.take_over_closes_window",
            Self::Run(RunQuestion::NewProject) => "waiting.new_project",
            Self::Run(RunQuestion::NewBlock) => "waiting.new_block",
            Self::Run(RunQuestion::RemoveRuns) => "waiting.remove_runs",
            Self::Run(RunQuestion::FreeSpace) => "waiting.free_space",
            Self::Unsaved(About::CloseWindow) => "waiting.unsaved_close_window",
            Self::Unsaved(About::CloseProject) => "waiting.unsaved_close_project",
            Self::Unsaved(About::OpenProject) => "waiting.unsaved_open_project",
            Self::Unsaved(About::ShowGraph) => "waiting.unsaved_show_graph",
        }
    }
}

/// The state of the unsaved changes at one moment. An answer "close without saving" holds
/// for exactly one such state.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct UnsavedState {
    /// The folder of the open project and whether it says "unsaved".
    pub project: Option<(PathBuf, bool)>,
    /// For every area: whether it holds changes that must be asked about, and its mark.
    pub areas: Vec<(Area, bool, u64)>,
}

impl UnsavedState {
    /// Whether some change must be asked about before it could go.
    pub fn must_ask(&self) -> bool {
        self.project.as_ref().is_some_and(|(_, unsaved)| *unsaved)
            || self.areas.iter().any(|(_, unsaved, _)| *unsaved)
    }

    /// The part of the changes that `next` would take away. Another graph takes the place of
    /// the one in the area Design; what the other areas hold stays there.
    fn at_stake(mut self, next: &Pending) -> Self {
        if next.about() == About::ShowGraph {
            self.areas.retain(|(area, ..)| *area == Area::Design);
        }
        self
    }
}

/// What the machine reads of the window. It never changes the window through it.
pub trait Look {
    /// The unsaved changes as they are now.
    fn unsaved(&self) -> UnsavedState;
    /// Whether a write is under way anywhere: the window may not close then.
    fn writing(&self) -> bool;
    /// Whether closing the window now would stop a run that goes on or is being started, or
    /// break off what the library installs or loads, without the agreement of the user.
    fn runs(&self) -> bool;
    /// The question on screen or waiting in line other than the one about unsaved changes:
    /// a path, the first start, the free profile, the approval of a project, a question about
    /// runs.
    fn other_question(&self) -> Option<Waiting>;
    /// How the save `request` for leaving went in `area`.
    fn save_state(&self, area: Area, request: SaveRequest) -> SaveState;
    /// The task that opens a project, while it runs or its result waits.
    fn opening(&self) -> Option<TaskId>;
}

/// What reaches the machine.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A way to leave was asked for by an action, an area or background work. Closing the
    /// window comes as [`Event::CloseRequested`].
    Wish(Pending),
    /// The window was asked to close (its X, the system, or the machine's own close).
    CloseRequested,
    /// The user answered the question `question`.
    Answer {
        /// The number of the question the answer was given to.
        question: u64,
        /// The answer.
        answer: UnsavedAnswer,
    },
    /// The dialog of the question about unsaved changes is no longer open.
    QuestionGone,
    /// The areas said how the saves for leaving `request` started.
    Asked {
        /// The save.
        request: SaveRequest,
        /// Every area asked, with how its save went so far.
        areas: Vec<(Area, SaveState)>,
    },
    /// The task `task` that opens a project brought `project`.
    Opened {
        /// The task.
        task: TaskId,
        /// The project.
        project: Box<ProjectInfo>,
    },
    /// The task that opens a project after the answer "close without saving" started (or
    /// could not, `None`).
    OpeningStarted(Option<TaskId>),
    /// A frame: the facts may have changed.
    Tick,
}

impl Event {
    /// The kind of this event.
    pub fn kind(&self) -> Kind {
        match self {
            Self::Wish(_) => Kind::Wish,
            Self::CloseRequested => Kind::CloseRequested,
            Self::Answer { .. } => Kind::Answer,
            Self::QuestionGone => Kind::QuestionGone,
            Self::Asked { .. } => Kind::Asked,
            Self::Opened { .. } => Kind::Opened,
            Self::OpeningStarted(_) => Kind::OpeningStarted,
            Self::Tick => Kind::Tick,
        }
    }
}

/// What the window does for the machine, in this order.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// The window may close in this frame.
    LetClose,
    /// The window stays open in this frame.
    CancelClose,
    /// Ask the system to close the window; it comes back as [`Event::CloseRequested`].
    SendClose,
    /// Ask whether what goes on (see [`Look::runs`]) may be stopped so that the window closes.
    /// Whoever asks closes the window again once it has stopped.
    AskAboutRuns,
    /// Show the question about unsaved changes numbered `question`.
    Ask {
        /// Its number.
        question: u64,
    },
    /// Take the question about unsaved changes off the screen.
    CloseQuestion,
    /// Bring the question on screen to the front, with the focus on its safe answer; with
    /// `say`, the status bar names it.
    AnswerFirst {
        /// The question.
        waiting: Waiting,
        /// Whether the status bar names it.
        say: bool,
    },
    /// Ask every area with unsaved changes to save them for leaving, as `request`, and tell
    /// the machine how they started ([`Event::Asked`]).
    SaveForLeaving(SaveRequest),
    /// Do what waited: close the project, start opening one (then tell the machine,
    /// [`Event::OpeningStarted`]), show one, show a graph. Never closing the window: that is
    /// [`Effect::SendClose`].
    Proceed(Pending),
    /// Show the text with this key in the status bar.
    Notice(&'static str),
    /// Say that the question was asked again because the changes changed.
    AskedAgain,
}

/// For what the user dropped the changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum For {
    /// Closing the window; `waits` while writes under way keep it open.
    Window {
        /// Whether the close is sent once no write is under way any more.
        waits: bool,
    },
    /// Opening a project, before the task that opens it started.
    Opening,
    /// Opening a project with this task.
    Task(TaskId),
}

/// The answer "close without saving" for exactly one state of the changes.
#[derive(Debug, Clone, PartialEq)]
struct Consent {
    state: UnsavedState,
    reason: For,
}

/// The question about unsaved changes.
#[derive(Debug, Clone, PartialEq)]
struct Question {
    id: u64,
    next: Pending,
    state: UnsavedState,
}

/// Where leaving stands.
#[derive(Debug, Clone, PartialEq, Default)]
enum Leave {
    #[default]
    Working,
    Asking(Question),
    Saving {
        next: Pending,
        request: SaveRequest,
        /// How the areas' saves went; `None` until they said how they started.
        asked: Option<Vec<(Area, SaveState)>>,
    },
    Waiting {
        next: Pending,
    },
    Dropping(Consent),
}

/// The window's half of the machine: see the table of the module.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Leaving {
    leave: Leave,
}

impl Leaving {
    /// The number of the question about unsaved changes on screen, if one is.
    pub fn asking(&self) -> Option<u64> {
        match &self.leave {
            Leave::Asking(question) => Some(question.id),
            _ => None,
        }
    }

    /// What the question on screen asks before, if one is.
    pub fn asking_about(&self) -> Option<About> {
        match &self.leave {
            Leave::Asking(question) => Some(question.next.about()),
            _ => None,
        }
    }

    /// What the saves for leaving are for, while one waits for them.
    pub fn saving_for(&self) -> Option<About> {
        match &self.leave {
            Leave::Saving { next, .. } => Some(next.about()),
            _ => None,
        }
    }

    /// Whether a way of leaving waits for saves or writes under way.
    pub fn waits(&self) -> bool {
        matches!(
            self.leave,
            Leave::Saving { .. }
                | Leave::Waiting { .. }
                | Leave::Dropping(Consent {
                    reason: For::Window { waits: true },
                    ..
                })
        )
    }

    /// Whether the window would close now without a question if it were asked to. For a system
    /// that asks before it ends the program and waits for the answer.
    pub fn lets_close(&self, look: &dyn Look) -> bool {
        let mut out = Vec::new();
        self.clone().close_requested(look, &mut out);
        out.contains(&Effect::LetClose)
    }

    /// Handles `event`, reading the window through `look`; returns what the window does.
    pub fn step(&mut self, event: Event, look: &dyn Look) -> Vec<Effect> {
        note(event.kind());
        let mut out = Vec::new();
        match event {
            Event::Wish(next) => self.wish(next, look, &mut out),
            Event::CloseRequested => self.close_requested(look, &mut out),
            Event::Answer { question, answer } => self.answer(question, answer, look, &mut out),
            Event::QuestionGone => {
                if matches!(self.leave, Leave::Asking(_)) {
                    self.leave = Leave::Working;
                }
            }
            Event::Asked { request, areas } => {
                if let Leave::Saving {
                    request: running,
                    asked,
                    ..
                } = &mut self.leave
                    && *running == request
                {
                    *asked = Some(areas);
                }
            }
            Event::Opened { task, project } => self.opened(task, project, look, &mut out),
            Event::OpeningStarted(task) => {
                if let Leave::Dropping(consent) = &mut self.leave
                    && consent.reason == For::Opening
                {
                    match task {
                        Some(task) => consent.reason = For::Task(task),
                        None => self.leave = Leave::Working,
                    }
                }
            }
            Event::Tick => self.tick(look, &mut out),
        }
        out
    }

    /// The question on screen: the one about unsaved changes, else another one.
    fn front(&self, look: &dyn Look) -> Option<Waiting> {
        match &self.leave {
            Leave::Asking(question) => Some(Waiting::Unsaved(question.next.about())),
            _ => look.other_question(),
        }
    }

    fn wish(&mut self, next: Pending, look: &dyn Look, out: &mut Vec<Effect>) {
        if let Some(waiting) = self.front(look) {
            // One question at a time: the wish does not pass it.
            out.push(Effect::AnswerFirst { waiting, say: true });
            return;
        }
        // A new wish ends an earlier way of leaving: a save for leaving goes on writing, but
        // nothing waits for it any more, and an earlier answer to drop no longer holds.
        self.leave = Leave::Working;
        self.decide(next, look, out);
    }

    /// Asks about `next` if something must be asked about, waits while a write is under way,
    /// else does it.
    fn decide(&mut self, next: Pending, look: &dyn Look, out: &mut Vec<Effect>) {
        let state = look.unsaved().at_stake(&next);
        if state.must_ask() {
            self.ask(next, state, out);
        } else if look.writing() {
            self.leave = Leave::Waiting { next };
            out.push(Effect::Notice("notice.leaving_after_save"));
        } else {
            self.proceed(next, look, out);
        }
    }

    /// Does `next`; nothing is unsaved, or the user agreed to drop it as it is now.
    fn proceed(&mut self, next: Pending, look: &dyn Look, out: &mut Vec<Effect>) {
        match next {
            Pending::CloseWindow => {
                let waits = look.writing();
                self.leave = Leave::Dropping(Consent {
                    state: look.unsaved(),
                    reason: For::Window { waits },
                });
                if !waits {
                    out.push(Effect::SendClose);
                }
            }
            other => {
                self.leave = Leave::Working;
                out.push(Effect::Proceed(other));
            }
        }
    }

    fn ask(&mut self, next: Pending, state: UnsavedState, out: &mut Vec<Effect>) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.leave = Leave::Asking(Question { id, next, state });
        out.push(Effect::Ask { question: id });
    }

    fn close_requested(&mut self, look: &dyn Look, out: &mut Vec<Effect>) {
        let writing = look.writing();
        let state = look.unsaved();
        if look.runs() {
            // A run is asked about before anything else, and never behind another question.
            // An earlier answer to close without saving ends: the user may keep the window.
            out.push(Effect::CancelClose);
            if let Leave::Dropping(Consent {
                reason: For::Window { .. },
                ..
            }) = self.leave
            {
                self.leave = Leave::Working;
            }
            match self.front(look) {
                Some(waiting) => Self::answer_first(waiting, out),
                None => out.push(Effect::AskAboutRuns),
            }
            return;
        }
        if let Leave::Dropping(consent) = &mut self.leave
            && let For::Window { waits } = &mut consent.reason
            && consent.state == state
        {
            if writing {
                *waits = true;
                out.push(Effect::CancelClose);
            } else {
                out.push(Effect::LetClose);
            }
            return;
        }
        if !writing && !state.must_ask() {
            // Nothing to lose: the window closes, a question on screen goes with it.
            out.push(Effect::LetClose);
            return;
        }
        out.push(Effect::CancelClose);
        if let Some(waiting) = self.front(look) {
            Self::answer_first(waiting, out);
            return;
        }
        if matches!(
            &self.leave,
            Leave::Saving {
                next: Pending::CloseWindow,
                ..
            } | Leave::Waiting {
                next: Pending::CloseWindow
            }
        ) {
            // Already on its way to close.
            return;
        }
        // Any other way of leaving under way ends here.
        self.leave = Leave::Working;
        self.decide(Pending::CloseWindow, look, out);
    }

    /// The window is asked to close while `waiting` is in front: one question at a time, no
    /// second one is asked. Unless the question asks about closing the window itself, the
    /// status bar says which one is answered first.
    fn answer_first(waiting: Waiting, out: &mut Vec<Effect>) {
        let about_closing = matches!(
            waiting,
            Waiting::Unsaved(About::CloseWindow)
                | Waiting::Run(
                    RunQuestion::BeforeClosing
                        | RunQuestion::BreakOffLoads
                        | RunQuestion::BreakOffTakeOver
                )
        );
        out.push(Effect::AnswerFirst {
            waiting,
            say: !about_closing,
        });
    }

    fn answer(
        &mut self,
        question: u64,
        answer: UnsavedAnswer,
        look: &dyn Look,
        out: &mut Vec<Effect>,
    ) {
        if answer == UnsavedAnswer::Open
            || !matches!(&self.leave, Leave::Asking(asked) if asked.id == question)
        {
            // An answer to a question that is not on screen counts for nothing.
            return;
        }
        let Leave::Asking(asked) = std::mem::take(&mut self.leave) else {
            return;
        };
        out.push(Effect::CloseQuestion);
        if answer == UnsavedAnswer::Cancel {
            // "Keep working" ends every way of leaving.
            return;
        }
        let state = look.unsaved().at_stake(&asked.next);
        if !state.must_ask() {
            // Nothing is left to save or to drop.
            self.decide(asked.next, look, out);
            return;
        }
        if state != asked.state {
            // The answer was for changes that are no longer the changes.
            self.ask(asked.next, state, out);
            out.push(Effect::AskedAgain);
            return;
        }
        match answer {
            UnsavedAnswer::Save => {
                let request = SaveRequest::fresh();
                self.leave = Leave::Saving {
                    next: asked.next,
                    request,
                    asked: None,
                };
                out.push(Effect::SaveForLeaving(request));
            }
            UnsavedAnswer::Discard => match asked.next {
                Pending::CloseWindow => {
                    let waits = look.writing();
                    self.leave = Leave::Dropping(Consent {
                        state,
                        reason: For::Window { waits },
                    });
                    if waits {
                        out.push(Effect::Notice("notice.leaving_after_save"));
                    } else {
                        out.push(Effect::SendClose);
                    }
                }
                Pending::OpenProject => {
                    self.leave = Leave::Dropping(Consent {
                        state,
                        reason: For::Opening,
                    });
                    out.push(Effect::Proceed(Pending::OpenProject));
                }
                next @ (Pending::CloseProject
                | Pending::ProjectOpened(_)
                | Pending::ShowGraph(_)) => {
                    out.push(Effect::Proceed(next));
                }
            },
            UnsavedAnswer::Open | UnsavedAnswer::Cancel => {}
        }
    }

    fn opened(
        &mut self,
        task: TaskId,
        project: Box<ProjectInfo>,
        look: &dyn Look,
        out: &mut Vec<Effect>,
    ) {
        let dropped_for_it = matches!(&self.leave, Leave::Dropping(consent)
            if consent.reason == For::Task(task) && consent.state == look.unsaved());
        if dropped_for_it && self.front(look).is_none() {
            // The user dropped the changes before the folder was chosen, and they have not
            // changed since.
            self.leave = Leave::Working;
            out.push(Effect::Proceed(Pending::ProjectOpened(project)));
        } else {
            self.wish(Pending::ProjectOpened(project), look, out);
        }
    }

    fn tick(&mut self, look: &dyn Look, out: &mut Vec<Effect>) {
        match &mut self.leave {
            Leave::Working | Leave::Asking(_) => {}
            Leave::Saving { request, asked, .. } => {
                let Some(asked) = asked else {
                    return;
                };
                for (area, state) in asked.iter_mut() {
                    if *state == SaveState::Running {
                        *state = look.save_state(*area, *request);
                    }
                }
                if asked.iter().any(|(_, state)| *state == SaveState::Running)
                    || look.other_question().is_some()
                {
                    // The end of a write wakes the window, and so does the answer to a
                    // question on screen; until then it waits.
                    return;
                }
                let all_saved = asked.iter().all(|(_, state)| *state == SaveState::Saved);
                let Leave::Saving { next, .. } = std::mem::take(&mut self.leave) else {
                    return;
                };
                if all_saved && !look.unsaved().at_stake(&next).must_ask() {
                    // As every way of leaving: it also waits for writes that are still
                    // under way elsewhere.
                    self.decide(next, look, out);
                } else {
                    out.push(Effect::Notice(match next {
                        Pending::ShowGraph(_) => "notice.not_saved_graph_stays",
                        _ => "notice.not_saved_not_closed",
                    }));
                }
            }
            Leave::Waiting { .. } => {
                if look.writing() || look.other_question().is_some() {
                    return;
                }
                let Leave::Waiting { next } = std::mem::take(&mut self.leave) else {
                    return;
                };
                self.decide(next, look, out);
            }
            Leave::Dropping(consent) => {
                let ended = match consent.reason {
                    For::Task(task) => look.opening() != Some(task),
                    For::Opening | For::Window { .. } => false,
                };
                if ended || consent.state != look.unsaved() {
                    self.leave = Leave::Working;
                    return;
                }
                if let For::Window { waits } = &mut consent.reason
                    && *waits
                    && !look.writing()
                {
                    *waits = false;
                    out.push(Effect::SendClose);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window without writes, runs and other questions, in which `area` holds changes.
    struct ChangesIn(Area);

    impl Look for ChangesIn {
        fn unsaved(&self) -> UnsavedState {
            UnsavedState {
                project: Some((PathBuf::from("lab"), false)),
                areas: vec![
                    (Area::Design, self.0 == Area::Design, 1),
                    (Area::Train, self.0 == Area::Train, 1),
                ],
            }
        }

        fn writing(&self) -> bool {
            false
        }

        fn runs(&self) -> bool {
            false
        }

        fn other_question(&self) -> Option<Waiting> {
            None
        }

        fn save_state(&self, _area: Area, _request: SaveRequest) -> SaveState {
            SaveState::Failed
        }

        fn opening(&self) -> Option<TaskId> {
            None
        }
    }

    #[test]
    fn another_graph_takes_only_the_changes_of_the_graph_away() {
        let show = || Pending::ShowGraph(GraphTarget::Open("graphs/other.json".to_owned()));
        let mut leaving = Leaving::default();
        let effects = leaving.step(Event::Wish(show()), &ChangesIn(Area::Train));
        assert_eq!(effects, [Effect::Proceed(show())]);
        leaving.step(Event::Wish(show()), &ChangesIn(Area::Design));
        assert_eq!(leaving.asking_about(), Some(About::ShowGraph));

        let mut leaving = Leaving::default();
        leaving.step(Event::Wish(Pending::CloseProject), &ChangesIn(Area::Train));
        assert_eq!(leaving.asking_about(), Some(About::CloseProject));
    }
}
