//! The window "Agents": what programs with a language model may read of the open project,
//! what they propose to change in it, and what they asked for.
//!
//! Most people never need it, so it is opened from the end of all settings, and from the
//! status bar only while proposals wait. Nothing an agent proposes happens before the person
//! accepts it here, seeing which lines of the file change. Accepting is bound to exactly the
//! proposal that was shown; it is not offered while the file was changed since the agent read
//! it, or while the graph it would replace is open with changes that are not saved. The buttons
//! that decide stay in view while the rest scrolls.
//!
//! What an agent writes and what its program calls itself are the words of someone else
//! ([`foreign`]).
//!
//! # Keys
//!
//! Tab goes through the controls, Page Up, Page Down, Home and End scroll. Escape takes back
//! the question whether a proposal is to go, and otherwise closes the window.

mod decision;
mod diff;
mod foreign;
mod view;

use crate::windows::WindowPlace;
use crate::{Services, UiTexts};
use diff::Difference;
use easylabs_egui_kit::focus::place_of;
use easylabs_workbench::{
    AgentProposal, AgentRelease, AgentsInfo, CoreFailure, Msg, ProjectInfo, ProjectSession,
    TaskHandle, TaskPoll, TaskRunner,
};
use egui::{Context, Id, Key, LayerId, Modifiers, ScrollArea, vec2};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

/// The width the window opens with.
const WIDTH: f32 = 640.0;

/// What the window needs besides its own state.
pub(crate) struct AgentsFacts<'a> {
    /// The texts in the language of the window.
    pub(crate) texts: &'a UiTexts,
    /// The open project.
    pub(crate) project: Option<&'a ProjectSession>,
    /// Where the window opens and stays.
    pub(crate) place: WindowPlace,
    /// Whether a question of the window waits, behind which nothing is done.
    pub(crate) question: bool,
}

/// What came of drawing the window.
#[derive(Debug, Default)]
pub(crate) struct AgentsOutcome {
    /// What to say to a screen reader and in the status bar.
    pub(crate) say: Option<String>,
    /// The person wants to approve the project first.
    pub(crate) approve: bool,
}

/// Files of the project that were written because the person decided so in this window.
#[derive(Debug)]
pub(crate) struct Written {
    /// The files, relative to the project folder.
    pub(crate) files: Vec<String>,
    /// The project as it is now, if it could be read again.
    pub(crate) project: Option<ProjectInfo>,
}

/// What the person decided.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Deed {
    /// Agents may read the project, and besides what is named here.
    Open(BTreeSet<AgentRelease>),
    /// Agents see nothing of the project any more.
    Close,
    /// The proposal `id`, which `sha256` names exactly, is carried out.
    Accept { id: String, sha256: String },
    /// The proposal `id` is removed.
    Reject { id: String, sha256: Option<String> },
    /// The change of the proposal `id` that was broken off is undone.
    Undo {
        id: String,
        sha256: String,
        written: Vec<String>,
    },
}

impl Deed {
    /// The key of the label of its background task.
    fn task(&self) -> &'static str {
        match self {
            Self::Open(_) | Self::Close => "task.agents_access",
            Self::Accept { .. } => "task.agents_accept",
            Self::Reject { .. } => "task.agents_reject",
            Self::Undo { .. } => "task.agents_undo",
        }
    }

    /// The key of the sentence that says it is done.
    fn done(&self) -> &'static str {
        match self {
            Self::Open(_) => "agents.done.open",
            Self::Close => "agents.done.closed",
            Self::Accept { .. } => "agents.done.accepted",
            Self::Reject { .. } => "agents.done.rejected",
            Self::Undo { .. } => "agents.done.undone",
        }
    }

    /// The key of the headline that says it failed.
    fn failed(&self) -> &'static str {
        match self {
            Self::Open(_) | Self::Close => "agents.failed.access",
            Self::Accept { .. } => "agents.failed.accept",
            Self::Reject { .. } => "agents.failed.reject",
            Self::Undo { .. } => "agents.failed.undo",
        }
    }
}

/// What the person did while the window was drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Act {
    /// Read everything again.
    LookAgain,
    /// Close the window.
    CloseWindow,
    /// Approve the project first.
    Approve,
    /// Choose what is released once agents are let in.
    Choose(BTreeSet<AgentRelease>),
    /// Show the proposal with this id.
    Show(String),
    /// Show more of its difference.
    More,
    /// Show the long line at this place of its difference in full.
    WholeLine(usize),
    /// Ask whether the proposal with this id really is to go.
    AskReject(String),
    /// Keep it.
    Keep,
    /// Copy the entry for the program of an agent.
    Copy(String),
    /// Do something.
    Do(Deed),
}

/// What takes the keyboard focus next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// The first control of the window, which shows its top then.
    Top,
    /// The answer that keeps a proposal.
    Keep,
    /// The button that asked whether a proposal is to go, once it was kept.
    Reject,
    /// "Look again", once everything was read that it asked for.
    LookAgain,
}

/// How to scroll the window.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Scroll {
    By(f32),
    Top,
    Bottom,
}

/// Something that failed, with the key of its headline and what its texts name.
#[derive(Debug)]
struct Problem {
    title: &'static str,
    failure: CoreFailure,
    /// The id of the proposal it is about, or an empty text.
    id: String,
}

/// The window "Agents", held by the window frame between frames.
#[derive(Debug, Default)]
pub(crate) struct AgentsWindow {
    open: bool,
    /// Whether the person worked in this window last: it takes Escape, and the keys of the
    /// area behind it do nothing.
    front: bool,
    /// Whether the window moves in front of the others in the next frame.
    raise: bool,
    /// The layer of the window, as last drawn.
    layer: Option<LayerId>,
    /// The widget that had the keyboard focus when it was last looked at.
    last_focus: Option<Id>,
    focus: Option<Focus>,
    /// Whether everything is to be read (again).
    wanted: bool,
    /// Whether "Look again" was pressed and is off until everything was read.
    looks_again: bool,
    reading: Option<(PathBuf, TaskHandle<AgentsInfo>)>,
    /// What was read last, or why it could not be.
    info: Option<Result<AgentsInfo, CoreFailure>>,
    /// What is released once agents are let in; only what is ticked, so nothing at first.
    choice: BTreeSet<AgentRelease>,
    /// The proposal shown.
    chosen: Option<String>,
    /// The difference of the proposal with this id and this checksum.
    difference: Option<(String, String, Difference)>,
    /// The proposal whose removal waits for a second click.
    asked_reject: Option<String>,
    doing: Option<(Deed, TaskHandle<Written>)>,
    problem: Option<Problem>,
    /// What was done last, in words.
    done: Option<String>,
    /// What the window still has to say.
    say: Option<String>,
}

impl AgentsWindow {
    /// Shows the window and reads everything again.
    pub(crate) fn open(&mut self) {
        self.open = true;
        self.front = true;
        self.raise = true;
        self.wanted = true;
        self.focus = Some(Focus::Top);
    }

    /// Whether the window is shown.
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// Whether the window is shown and the person worked in it last.
    pub(crate) fn is_front(&self) -> bool {
        self.open && self.front
    }

    /// Another window was opened over this one: this one no longer takes the keys.
    pub(crate) fn step_back(&mut self) {
        self.front = false;
    }

    /// The window over this one was closed with Escape: this one takes the keys again.
    pub(crate) fn come_forward(&mut self) {
        self.front = true;
    }

    /// The Escape key: keeps the proposal that was asked about, else closes the window.
    pub(crate) fn escape(&mut self) {
        if self.asked_reject.take().is_none() {
            self.close();
        } else {
            self.focus = Some(Focus::Reject);
        }
    }

    fn close(&mut self) {
        self.open = false;
        self.asked_reject = None;
        self.done = None;
        self.problem = None;
    }

    /// Whether a decision of the person is being carried out, which closing the project would
    /// leave behind.
    pub(crate) fn writes(&self) -> bool {
        self.doing.is_some()
    }

    /// Something changed that the window shows: it reads everything again if it is open.
    pub(crate) fn look_again(&mut self) {
        self.wanted = true;
    }

    /// Forgets the project, when it closes or another one opens; the window closes with it.
    pub(crate) fn forget(&mut self) {
        *self = Self::default();
    }

    /// Takes what background tasks brought and starts reading if that is due. Called once per
    /// frame, open or not. Gives the files a decision wrote.
    pub(crate) fn poll(
        &mut self,
        project: Option<&ProjectSession>,
        texts: &UiTexts,
        tasks: &TaskRunner,
        services: &Services,
    ) -> Option<Written> {
        let written = self.poll_doing(texts);
        self.poll_reading(project);
        let allowed = project.filter(|open| open.info.profile.profile().is_some());
        if self.open
            && self.wanted
            && self.reading.is_none()
            && self.doing.is_none()
            && let Some(open) = allowed
        {
            self.wanted = false;
            let core = Arc::clone(&services.core);
            let info = open.info.clone();
            let folder = info.folder.clone();
            let task = tasks.spawn(Msg::new("task.agents_read"), false, move |task| {
                core.agents(&info, task)
            });
            self.reading = Some((folder, task));
        }
        written
    }

    /// What there is to say of what [`poll`](Self::poll) took in, once.
    pub(crate) fn take_said(&mut self) -> Option<String> {
        self.say.take()
    }

    fn poll_doing(&mut self, texts: &UiTexts) -> Option<Written> {
        let (_, task) = self.doing.as_ref()?;
        let result = match task.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(result) => Some(result),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        let (deed, _) = self.doing.take()?;
        // Whatever came of it, what the window shows may be old now. The control that was
        // pressed is gone with it, except a tick in a project that is open.
        self.wanted = true;
        let was_open = matches!(&self.info, Some(Ok(info)) if info.released.is_some());
        let a_tick = was_open && matches!(deed, Deed::Open(_));
        if self.front && !a_tick {
            self.focus = Some(Focus::Top);
        }
        match result? {
            Ok(written) => {
                // Known at once: the next tick starts from what holds now, so that it never
                // releases again what was just taken back.
                if let Some(Ok(info)) = &mut self.info {
                    match &deed {
                        Deed::Open(kinds) => info.released = Some(kinds.clone()),
                        Deed::Close => {
                            info.released = None;
                            // Whoever lets agents in again ticks again what they may see besides.
                            self.choice.clear();
                        }
                        Deed::Accept { .. } | Deed::Reject { .. } | Deed::Undo { .. } => {}
                    }
                }
                let file = written.files.first().map(|file| foreign::short(file, 200));
                let file = file.unwrap_or_default();
                let done = texts.format(deed.done(), &[("file", file.as_str())]);
                self.done = Some(done.clone());
                self.say = Some(done);
                Some(written)
            }
            Err(failure) => {
                let title = deed.failed();
                self.say = Some(texts.text(title));
                let id = match deed {
                    Deed::Accept { id, .. } | Deed::Reject { id, .. } | Deed::Undo { id, .. } => id,
                    Deed::Open(_) | Deed::Close => String::new(),
                };
                self.problem = Some(Problem { title, failure, id });
                None
            }
        }
    }

    fn poll_reading(&mut self, project: Option<&ProjectSession>) {
        let Some((folder, task)) = &self.reading else {
            return;
        };
        let result = match task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(result) => Some(result),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        let current = project.is_some_and(|open| open.info.folder == *folder);
        self.reading = None;
        if std::mem::take(&mut self.looks_again) && self.front {
            self.focus = Some(Focus::LookAgain);
        }
        let Some(result) = result.filter(|_| current) else {
            return;
        };
        if let Ok(info) = &result {
            self.follow(info);
        }
        self.info = Some(result);
    }

    /// Keeps the choice of the person in step with `info`: the proposal shown stays while it
    /// waits, else the first one is shown.
    fn follow(&mut self, info: &AgentsInfo) {
        let waits = |id: &String| info.proposals.iter().any(|one| one.id == *id);
        self.asked_reject = self.asked_reject.take().filter(waits);
        self.chosen = self
            .chosen
            .take()
            .filter(waits)
            .or_else(|| info.proposals.first().map(|one| one.id.clone()));
        self.compare(info);
    }

    /// Prepares the difference of the proposal shown, unless it is there already.
    fn compare(&mut self, info: &AgentsInfo) {
        let shown = info
            .proposals
            .iter()
            .find(|one| Some(&one.id) == self.chosen.as_ref());
        let change = shown.and_then(|one| Some((&one.id, one.change.as_ref().ok()?)));
        let Some((id, change)) = change else {
            self.difference = None;
            return;
        };
        // The file as it is now can change while the proposal stays the same.
        let next = Difference::new(&change.lines);
        let same = self.difference.as_ref().is_some_and(|(of, sha256, known)| {
            of == id && *sha256 == change.sha256 && known.is_of(&next)
        });
        if !same {
            self.difference = Some((id.clone(), change.sha256.clone(), next));
        }
    }

    /// The proposal shown.
    fn proposal<'i>(&self, info: &'i AgentsInfo) -> Option<&'i AgentProposal> {
        let chosen = self.chosen.as_ref()?;
        info.proposals.iter().find(|one| one.id == *chosen)
    }

    /// Draws the window, if it is open.
    pub(crate) fn ui(
        &mut self,
        ctx: &Context,
        facts: &AgentsFacts<'_>,
        tasks: &TaskRunner,
        services: &Services,
    ) -> AgentsOutcome {
        let mut outcome = AgentsOutcome::default();
        if self.open {
            let mut acts = Vec::new();
            self.window(ctx, facts, &mut acts);
            if facts.question {
                acts.clear();
            }
            for act in acts {
                self.act(ctx, act, facts, tasks, services, &mut outcome);
            }
        }
        outcome.say = self.say.take();
        outcome
    }

    fn window(&mut self, ctx: &Context, facts: &AgentsFacts<'_>, acts: &mut Vec<Act>) {
        let scroll = self.keys(ctx);
        let shown = egui::Window::new(facts.texts.text("agents.title"))
            .id(window_id())
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .default_width(WIDTH)
            .default_height(facts.place.height)
            .constrain_to(facts.place.room_of(ctx, window_id()))
            .show(ctx, |ui| {
                view::head(ui, self, facts, acts);
                ui.separator();
                let above = decision::room_above(ui, self, facts);
                let mut area = ScrollArea::vertical()
                    .id_salt("easylabs.agents.scroll")
                    .max_height(above.unwrap_or_else(|| ui.available_height()))
                    .auto_shrink([false, true]);
                if self.focus == Some(Focus::Top) {
                    // What came of a decision stands at the top.
                    area = area.vertical_scroll_offset(0.0);
                }
                area.show(ui, |ui| {
                    view::body(ui, self, facts, above.is_none(), acts);
                    // After what is in it: the first scroll area that ends takes the way to
                    // go, and that would be the list of the proposals.
                    if let Some(scroll) = scroll {
                        let distance = match scroll {
                            Scroll::By(distance) => distance,
                            Scroll::Top => -1.0e9,
                            Scroll::Bottom => 1.0e9,
                        };
                        ui.scroll_with_delta(vec2(0.0, -distance));
                    }
                });
                if above.is_some() {
                    decision::below(ui, self, facts, acts);
                }
            });
        // What was to take the focus and was not drawn is not waited for.
        self.focus = None;
        if let Some(window) = shown {
            let layer = window.response.layer_id;
            self.layer = Some(layer);
            if std::mem::take(&mut self.raise) {
                ctx.move_to_top(layer);
                ctx.request_repaint();
            }
        }
        self.track_front(ctx);
    }

    /// Whether the person worked in this window last: where the last press was, or where the
    /// keyboard focus last moved to.
    fn track_front(&mut self, ctx: &Context) {
        let Some(layer) = self.layer else {
            return;
        };
        let pressed = ctx.input(|input| {
            input
                .pointer
                .any_pressed()
                .then(|| input.pointer.interact_pos())
                .flatten()
        });
        let focus = ctx.memory(|memory| memory.focused());
        let moved = focus != self.last_focus;
        self.last_focus = focus;
        if let Some(at) = pressed {
            self.front = ctx.layer_id_at(at) == Some(layer);
        } else if moved && let Some((of_focus, _)) = focus.and_then(|id| place_of(ctx, id)) {
            self.front = of_focus == layer;
        }
    }

    /// The keys that scroll the window, taken before its widgets see them.
    fn keys(&self, ctx: &Context) -> Option<Scroll> {
        if !self.front || ctx.text_edit_focused() {
            return None;
        }
        let page = (ctx.content_rect().height() / 2.0).max(1.0);
        let pressed = |key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::PageUp) {
            Some(Scroll::By(-page))
        } else if pressed(Key::PageDown) {
            Some(Scroll::By(page))
        } else if pressed(Key::Home) {
            Some(Scroll::Top)
        } else if pressed(Key::End) {
            Some(Scroll::Bottom)
        } else {
            None
        }
    }

    fn act(
        &mut self,
        ctx: &Context,
        act: Act,
        facts: &AgentsFacts<'_>,
        tasks: &TaskRunner,
        services: &Services,
        outcome: &mut AgentsOutcome,
    ) {
        ctx.request_repaint();
        match act {
            Act::LookAgain => {
                self.done = None;
                self.problem = None;
                self.wanted = true;
                self.looks_again = true;
            }
            Act::CloseWindow => self.close(),
            Act::Approve => outcome.approve = true,
            Act::Choose(kinds) => self.choice = kinds,
            Act::Show(id) => {
                self.chosen = Some(id);
                self.asked_reject = None;
                if let Some(Ok(info)) = self.info.take() {
                    self.compare(&info);
                    self.info = Some(Ok(info));
                }
            }
            Act::More => {
                if let Some((_, _, difference)) = &mut self.difference {
                    difference.open_more();
                }
            }
            Act::WholeLine(at) => {
                if let Some((_, _, difference)) = &mut self.difference {
                    difference.show_whole(at);
                }
            }
            Act::AskReject(id) => {
                self.asked_reject = Some(id);
                self.focus = Some(Focus::Keep);
            }
            Act::Keep => {
                self.asked_reject = None;
                self.focus = Some(Focus::Reject);
            }
            Act::Copy(entry) => {
                ctx.copy_text(entry);
                self.say = Some(facts.texts.text("shell.copied"));
            }
            Act::Do(deed) => {
                if let Some(open) = facts.project {
                    self.start(deed, open.info.clone(), tasks, services);
                }
            }
        }
    }

    /// Has the core carry out `deed`, one at a time.
    fn start(&mut self, deed: Deed, info: ProjectInfo, tasks: &TaskRunner, services: &Services) {
        if self.doing.is_some() {
            return;
        }
        self.done = None;
        self.problem = None;
        self.asked_reject = None;
        // What is being read may be old once this is done; it is read again then.
        self.reading = None;
        let core = Arc::clone(&services.core);
        let asked = deed.clone();
        // What the person decided from: the core refuses the change if something else holds.
        let shown = match &self.info {
            Some(Ok(info)) => info.released.clone(),
            _ => None,
        };
        let task = tasks.spawn(Msg::new(deed.task()), false, move |task| {
            let files = match asked {
                Deed::Open(kinds) => {
                    core.open_to_agents(&info, shown.as_ref(), &kinds, task)?;
                    Vec::new()
                }
                Deed::Close => {
                    core.close_to_agents(&info, task)?;
                    Vec::new()
                }
                Deed::Accept { id, sha256 } => {
                    vec![core.accept_agent_proposal(&info, &id, &sha256, task)?]
                }
                Deed::Reject { id, sha256 } => {
                    core.reject_agent_proposal(&info, &id, sha256.as_deref(), task)?;
                    Vec::new()
                }
                Deed::Undo {
                    id,
                    sha256,
                    written,
                } => {
                    core.undo_agent_change(&info, &id, &sha256, task)?;
                    written
                }
            };
            // The change is made; that the project cannot be read again takes nothing back.
            let project = if files.is_empty() {
                None
            } else {
                core.open_project(&info.folder).ok()
            };
            Ok(Written { files, project })
        });
        self.doing = Some((deed, task));
    }
}

/// The id of the window.
fn window_id() -> Id {
    Id::unique("easylabs.agents")
}
