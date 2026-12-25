//! The machine of saving, asking and leaving, alone, against a model of its own that knows
//! the true content of the disk.
//!
//! The steps the test plays are derived from the kinds of events the machine knows
//! ([`Kind::ALL`], through an exhaustive `match`): a new kind of event does not compile until
//! the test plays it, and a kind that no sequence brought to the machine fails the test.
//!
//! The world around the machine: one document with undo and redo, a thread for saves that
//! runs writes one after the other in start order (each works or fails), results that reach
//! the window late, out of order, twice or never, the question about unsaved changes, another
//! question that comes and goes, the task that asks for a folder, and the system that closes
//! the window when asked.
//!
//! After every step the test checks:
//!
//! - (a) "saved" only if the true disk holds exactly the revision shown and no write of it is
//!   under way; "saving" only if the writes under way would put it there; "unsaved" only if
//!   they would not (as far as the window can know: not while a result it has not seen yet,
//!   or one that was lost, leaves the disk open);
//! - (b) a document goes (project closed or replaced, window closed) only if the true disk
//!   holds what it shows with no write of it under way, or after "Close without saving" to a
//!   question shown for exactly that state;
//! - (c) at most one question on screen; a question is asked only while none is; an answer
//!   counts only for the question on screen and ends it; nothing is done behind a question;
//!   the question named first is the one on screen;
//! - (d) the window never closes, and is never asked to close, while a write is under way;
//! - (e) waiting needs no frames: a second tick with nothing changed does nothing, and a tick
//!   with no write under way and no question on screen leaves nothing waiting;
//! - (f) the window never closes while a run goes on, whatever question waits: the runs are
//!   asked about, and only while no other question is on screen;
//! - (g) the window says beforehand whether it would close now, for a system that asks before it
//!   ends the program.

mod common;

use easylabs_gui::dialogs::UnsavedAnswer;
use easylabs_gui::saving::{
    Disk, DocSaves, Effect, Event, Kind, Leaving, Look, Pending, RunQuestion, Status, UnsavedState,
    Waiting, WriteEnd, WriteId, take_seen,
};
use easylabs_gui::{GraphTarget, SaveRequest, SaveState};
use easylabs_i18n::Language;
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{
    Area, Core as _, Difficulty, FakeCore, LocalizedText, NewProject, ProjectInfo, TaskContext,
    TaskId, TemplateInfo,
};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;

// ---------------------------------------------------------------------------------------
// The steps, derived from the kinds of events of the machine.

/// A way to leave the user or an area asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Wish {
    Close,
    Open,
    Show,
    Graph,
}

/// An answer to the question about unsaved changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Answer {
    Save,
    Discard,
    KeepWorking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Step {
    /// An edit, also one that comes from background work while a question is open.
    Edit,
    Undo,
    Redo,
    /// The user saves (only while the document is unsaved and no question is open).
    Save,
    /// The thread for saves runs the oldest write; it works or fails.
    Run {
        works: bool,
    },
    /// The window takes the result of a write that ran: the oldest one, or the newest one
    /// (out of order).
    Take {
        newest: bool,
    },
    /// A result the window took already comes again.
    TakeAgain,
    /// The result of the oldest write that ran is gone: whether it wrote is not known.
    Lose,
    Wish(Wish),
    /// The user asks the window to close.
    CloseRequested,
    /// The system brings the close the window asked for.
    System,
    Answer(Answer),
    /// An answer to a question that is no longer on screen.
    StaleAnswer,
    /// The dialog of the question went away without an answer.
    QuestionGone,
    /// The areas' answer for an earlier save for leaving comes late.
    StaleAsked,
    /// The task that asks for a folder brings a project.
    FolderChosen,
    /// The task that asks for a folder ends without one.
    FolderCancelled,
    /// A project comes from an opening the machine does not know.
    StaleOpened,
    Tick,
    /// Another question (a path, the free profile) comes on screen, or is answered.
    OtherAsks,
    OtherAnswered,
    /// A run starts (also one whose start was asked for before a question opened).
    RunStarts,
    /// The run ends by itself, or because the user agreed to stop it: with the question about
    /// it open, the window is asked to close again, as it was asked.
    RunEnds,
    /// The user keeps the window open for the run.
    RunKept,
}

/// The steps that bring events of `kind` to the machine. The `match` has no wildcard: a new
/// kind does not compile until it is played here.
fn steps_for(kind: Kind) -> Vec<Step> {
    match kind {
        // A document is read when a project is shown.
        Kind::Read => vec![Step::Wish(Wish::Show), Step::FolderChosen],
        Kind::Shown => vec![Step::Edit, Step::Undo, Step::Redo],
        Kind::WriteStarted => vec![Step::Save, Step::Answer(Answer::Save)],
        Kind::WriteEnded => vec![
            Step::Run { works: true },
            Step::Run { works: false },
            Step::Take { newest: false },
            Step::Take { newest: true },
            Step::TakeAgain,
            Step::Lose,
        ],
        Kind::Closed => vec![Step::Wish(Wish::Close)],
        Kind::Wish => vec![
            Step::Wish(Wish::Close),
            Step::Wish(Wish::Open),
            Step::Wish(Wish::Show),
        ],
        Kind::CloseRequested => vec![Step::CloseRequested, Step::System],
        Kind::Answer => vec![
            Step::Answer(Answer::Save),
            Step::Answer(Answer::Discard),
            Step::Answer(Answer::KeepWorking),
            Step::StaleAnswer,
        ],
        Kind::QuestionGone => vec![Step::QuestionGone],
        Kind::Asked => vec![Step::Answer(Answer::Save), Step::StaleAsked],
        Kind::Opened => vec![Step::FolderChosen, Step::StaleOpened],
        Kind::OpeningStarted => vec![Step::Wish(Wish::Open), Step::FolderCancelled],
        Kind::Tick => vec![Step::Tick],
    }
}

/// What happens around the machine without being one of its events.
const AROUND: [Step; 5] = [
    Step::OtherAsks,
    Step::OtherAnswered,
    Step::RunStarts,
    Step::RunEnds,
    Step::RunKept,
];

/// Every step the test plays: those of every kind of event, and those around the machine.
fn alphabet() -> Vec<Step> {
    let mut steps: Vec<Step> = Kind::ALL.iter().copied().flat_map(steps_for).collect();
    steps.extend(AROUND);
    steps.sort();
    steps.dedup();
    steps
}

// ---------------------------------------------------------------------------------------
// The world and the model.

#[derive(Debug, Clone)]
struct Doc {
    id: u32,
    saves: DocSaves<u32>,
    /// The revisions as undo and redo see them; a new edit is a new revision.
    done: Vec<u32>,
    undone: Vec<u32>,
    base: u32,
    next: u32,
    /// Grows with every change of what is shown, as the revision of a document does.
    stamp: u64,
}

impl Doc {
    fn read(id: u32) -> Self {
        Self {
            id,
            saves: DocSaves::read(0),
            done: Vec::new(),
            undone: Vec::new(),
            base: 0,
            next: 1,
            stamp: 0,
        }
    }

    fn shown(&self) -> u32 {
        self.done.last().copied().unwrap_or(self.base)
    }

    fn status(&self) -> Status {
        self.saves.status(self.shown())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Write {
    id: WriteId,
    doc: u32,
    rev: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ran {
    id: WriteId,
    doc: u32,
    end: WriteEnd,
}

#[derive(Debug, Clone)]
struct World {
    info: Rc<ProjectInfo>,
    leaving: Leaving,
    doc: Option<Doc>,
    next_doc: u32,
    /// The true content of the disk: the revision in the file of each document.
    disk: BTreeMap<u32, u32>,
    /// The writes the thread for saves has not run yet, in start order.
    queue: VecDeque<Write>,
    /// The writes that ran and whose result the window has not taken yet, in run order.
    results: Vec<Ran>,
    /// Results the window took.
    taken: Vec<Ran>,
    /// Whether some result of the open document was lost since it was read.
    lost: bool,
    /// The question about unsaved changes on screen, and the state it was shown for.
    question: Option<(u64, Option<(u32, u64)>)>,
    earlier_questions: Vec<u64>,
    other: bool,
    /// Whether a run goes on, and whether the question before closing about it is on screen.
    running: bool,
    asking_about_run: bool,
    opening: Option<TaskId>,
    next_task: u64,
    requests: Vec<SaveRequest>,
    close_sent: bool,
    closed: bool,
    /// The answer "Close without saving" was given to a question shown for this document in
    /// this state.
    consent: Option<(u32, u64)>,
    story: Vec<String>,
}

/// Ends the step with the message of a broken rule when `$cond` does not hold.
macro_rules! rule {
    ($world:expr, $cond:expr, $($message:tt)+) => {
        if !$cond {
            return Err(format!("{}\n{}", format!($($message)+), $world.story.join("\n")));
        }
    };
}

impl Look for World {
    fn unsaved(&self) -> UnsavedState {
        match &self.doc {
            Some(doc) => {
                let unsaved = doc.status() == Status::Unsaved;
                UnsavedState {
                    project: Some((PathBuf::from(format!("project-{}", doc.id)), unsaved)),
                    areas: vec![(Area::Design, unsaved, (u64::from(doc.id) << 40) ^ doc.stamp)],
                }
            }
            None => UnsavedState::default(),
        }
    }

    fn writing(&self) -> bool {
        !self.queue.is_empty() || !self.results.is_empty()
    }

    fn runs(&self) -> bool {
        self.running
    }

    fn other_question(&self) -> Option<Waiting> {
        if self.other {
            Some(Waiting::Path)
        } else {
            self.asking_about_run
                .then_some(Waiting::Run(RunQuestion::BeforeClosing))
        }
    }

    fn save_state(&self, area: Area, request: SaveRequest) -> SaveState {
        match (&self.doc, area) {
            (Some(doc), Area::Design) => doc.saves.leave_state(request, doc.shown()),
            _ => SaveState::Failed,
        }
    }

    fn opening(&self) -> Option<TaskId> {
        self.opening
    }
}

/// What a step did, for the checks after it.
#[derive(Debug, Default)]
struct Seen {
    effects: Vec<Effect>,
}

impl World {
    fn new(info: Rc<ProjectInfo>) -> Self {
        let mut disk = BTreeMap::new();
        disk.insert(1, 0);
        Self {
            info,
            leaving: Leaving::default(),
            doc: Some(Doc::read(1)),
            next_doc: 2,
            disk,
            queue: VecDeque::new(),
            results: Vec::new(),
            taken: Vec::new(),
            lost: false,
            question: None,
            earlier_questions: Vec::new(),
            other: false,
            running: false,
            asking_about_run: false,
            opening: None,
            next_task: 1,
            requests: Vec::new(),
            close_sent: false,
            closed: false,
            consent: None,
            story: Vec::new(),
        }
    }

    fn on_screen(&self) -> bool {
        self.question.is_some() || self.other || self.asking_about_run
    }

    /// Whether `step` can happen now; a step that cannot is not played.
    fn can(&self, step: Step) -> bool {
        let doc = self.doc.as_ref();
        match step {
            Step::Edit => doc.is_some(),
            // Keys and buttons do nothing behind a question.
            Step::Undo => !self.on_screen() && doc.is_some_and(|doc| !doc.done.is_empty()),
            Step::Redo => !self.on_screen() && doc.is_some_and(|doc| !doc.undone.is_empty()),
            Step::Save => {
                !self.on_screen() && doc.is_some_and(|doc| doc.status() == Status::Unsaved)
            }
            Step::Run { .. } => !self.queue.is_empty(),
            Step::Take { .. } | Step::Lose => !self.results.is_empty(),
            Step::TakeAgain => !self.taken.is_empty(),
            Step::Wish(_) | Step::CloseRequested | Step::Tick => true,
            Step::System => self.close_sent,
            Step::Answer(_) | Step::QuestionGone => self.question.is_some(),
            Step::StaleAnswer => !self.earlier_questions.is_empty(),
            Step::StaleAsked => !self.requests.is_empty(),
            Step::FolderChosen | Step::FolderCancelled => self.opening.is_some(),
            Step::StaleOpened => true,
            // Another question comes on screen only while none is (it waits in line).
            Step::OtherAsks => !self.on_screen(),
            Step::OtherAnswered => self.other,
            Step::RunStarts => !self.running,
            Step::RunEnds => self.running,
            Step::RunKept => self.asking_about_run,
        }
    }

    fn step_machine(&mut self, event: Event, seen: &mut Seen) -> Result<(), String> {
        let before_on_screen = self.on_screen();
        let is_answer = matches!(event, Event::Answer { .. });
        let mut leaving = std::mem::take(&mut self.leaving);
        let said = matches!(event, Event::CloseRequested).then(|| leaving.lets_close(&*self));
        let effects = leaving.step(event, &*self);
        self.leaving = leaving;
        // (g) whoever asks beforehand hears what the wish to close then does.
        rule!(
            self,
            said.is_none_or(|said| said == effects.contains(&Effect::LetClose)),
            "(g) the window said {said:?}, then came {effects:?}"
        );
        let mut closed_question = false;
        for effect in effects {
            seen.effects.push(effect.clone());
            // (c) nothing is done behind a question, unless it is the answer to it.
            if matches!(effect, Effect::Proceed(_) | Effect::SaveForLeaving(_)) {
                rule!(
                    self,
                    !before_on_screen || is_answer,
                    "(c) {effect:?} behind a question on screen"
                );
            }
            self.carry_out(effect, &mut closed_question, seen)?;
        }
        Ok(())
    }

    fn carry_out(
        &mut self,
        effect: Effect,
        closed_question: &mut bool,
        seen: &mut Seen,
    ) -> Result<(), String> {
        match effect {
            Effect::LetClose => {
                // (d) never while a write is under way.
                rule!(
                    self,
                    self.queue.is_empty(),
                    "(d) the window closed while a write ran"
                );
                // (f) never while a run goes on.
                rule!(
                    self,
                    !self.running,
                    "(f) the window closed while a run went on"
                );
                self.check_loss("the window closed")?;
                self.closed = true;
            }
            Effect::CancelClose => {}
            Effect::SendClose => {
                rule!(
                    self,
                    !self.writing(),
                    "(d) the window asked to close while a write was under way"
                );
                rule!(
                    self,
                    self.question.is_none(),
                    "(c) the window asked to close behind the question about unsaved changes"
                );
                self.close_sent = true;
            }
            Effect::Ask { question } => {
                // (c) one question at a time.
                rule!(
                    self,
                    (self.question.is_none() || *closed_question)
                        && !self.other
                        && !self.asking_about_run,
                    "(c) a second question was asked"
                );
                let state = self.doc.as_ref().map(|doc| (doc.id, doc.stamp));
                self.question = Some((question, state));
            }
            Effect::AskAboutRuns => {
                rule!(
                    self,
                    self.running,
                    "(f) asked about a run, but none goes on"
                );
                rule!(
                    self,
                    !self.on_screen(),
                    "(c) the run was asked about behind another question"
                );
                self.asking_about_run = true;
            }
            Effect::CloseQuestion => {
                if let Some((id, _)) = self.question.take() {
                    self.earlier_questions.push(id);
                }
                *closed_question = true;
            }
            Effect::AnswerFirst { waiting, .. } => {
                let named = match waiting {
                    Waiting::Unsaved(_) => self.question.is_some(),
                    Waiting::Path => self.other && self.question.is_none(),
                    Waiting::Run(RunQuestion::BeforeClosing) => {
                        self.asking_about_run && self.question.is_none() && !self.other
                    }
                    Waiting::FirstStart
                    | Waiting::FreeProfile(_)
                    | Waiting::Approve(_)
                    | Waiting::Run(
                        RunQuestion::FreeProfile
                        | RunQuestion::BreakOffLoads
                        | RunQuestion::BreakOffTakeOver
                        | RunQuestion::BeforeLeavingProject
                        | RunQuestion::NewProject
                        | RunQuestion::NewBlock
                        | RunQuestion::RemoveRuns
                        | RunQuestion::FreeSpace,
                    ) => false,
                };
                rule!(
                    self,
                    named,
                    "(c) {waiting:?} was named, but is not on screen"
                );
            }
            Effect::SaveForLeaving(request) => {
                self.requests.push(request);
                let mut areas = Vec::new();
                if self
                    .doc
                    .as_ref()
                    .is_some_and(|doc| doc.status() == Status::Unsaved)
                {
                    let write = self.start_write();
                    if let Some(doc) = &mut self.doc {
                        doc.saves.for_leaving(request, write);
                        areas.push((Area::Design, doc.saves.leave_state(request, doc.shown())));
                    }
                }
                self.step_machine(Event::Asked { request, areas }, seen)?;
            }
            Effect::Proceed(next) => match next {
                Pending::CloseWindow => {
                    return Err(format!(
                        "the machine asked to close the window other than through the system\n{}",
                        self.story.join("\n")
                    ));
                }
                Pending::CloseProject => {
                    self.check_loss("the project closed")?;
                    self.close_doc();
                }
                Pending::OpenProject => {
                    let task = TaskId(self.next_task);
                    self.next_task += 1;
                    self.opening = Some(task);
                    self.step_machine(Event::OpeningStarted(Some(task)), seen)?;
                }
                Pending::ProjectOpened(_) | Pending::ShowGraph(_) => {
                    self.check_loss("another project or graph was shown")?;
                    self.close_doc();
                    let id = self.next_doc;
                    self.next_doc += 1;
                    self.disk.insert(id, 0);
                    self.doc = Some(Doc::read(id));
                    self.lost = false;
                }
            },
            Effect::Notice(_) | Effect::AskedAgain => {}
        }
        Ok(())
    }

    fn close_doc(&mut self) {
        if let Some(doc) = self.doc.take() {
            doc.saves.closed();
        }
        self.consent = None;
    }

    /// (b) the document as shown may go: on disk, nothing of it under way, or dropped by
    /// the user for exactly this state.
    fn check_loss(&self, what: &str) -> Result<(), String> {
        let Some(doc) = &self.doc else {
            return Ok(());
        };
        let on_disk = self.disk.get(&doc.id) == Some(&doc.shown())
            && !self.queue.iter().any(|write| write.doc == doc.id);
        let dropped = self.consent == Some((doc.id, doc.stamp));
        rule!(
            self,
            on_disk || dropped,
            "(b) {what}, and revision {} was lost (disk {:?}, consent {:?})",
            doc.shown(),
            self.disk.get(&doc.id),
            self.consent
        );
        Ok(())
    }

    fn start_write(&mut self) -> WriteId {
        let id = WriteId::fresh();
        if let Some(doc) = &mut self.doc {
            let rev = doc.shown();
            doc.saves.started(id, rev);
            self.queue.push_back(Write {
                id,
                doc: doc.id,
                rev,
            });
        }
        id
    }

    fn deliver(&mut self, ran: Ran) {
        if let Some(doc) = &mut self.doc
            && doc.id == ran.doc
        {
            doc.saves.ended(ran.id, ran.end);
            if ran.end == WriteEnd::Lost {
                self.lost = true;
            }
        }
    }

    fn change(&mut self, step: Step) {
        let Some(doc) = &mut self.doc else {
            return;
        };
        match step {
            Step::Edit => {
                let rev = doc.next;
                doc.next += 1;
                doc.done.push(rev);
                doc.undone.clear();
            }
            Step::Undo => {
                if let Some(rev) = doc.done.pop() {
                    doc.undone.push(rev);
                }
            }
            Step::Redo => {
                if let Some(rev) = doc.undone.pop() {
                    doc.done.push(rev);
                }
            }
            _ => return,
        }
        doc.stamp += 1;
        doc.saves.shown(doc.shown());
    }

    /// Plays `step` and checks every rule after it.
    fn play(&mut self, step: Step) -> Result<Seen, String> {
        self.story.push(format!("{step:?}"));
        let mut seen = Seen::default();
        match step {
            Step::Edit | Step::Undo | Step::Redo => self.change(step),
            Step::Save => {
                self.start_write();
            }
            Step::Run { works } => {
                if let Some(write) = self.queue.pop_front() {
                    if works {
                        self.disk.insert(write.doc, write.rev);
                    }
                    let end = if works {
                        WriteEnd::Wrote
                    } else {
                        WriteEnd::Failed
                    };
                    self.results.push(Ran {
                        id: write.id,
                        doc: write.doc,
                        end,
                    });
                }
            }
            Step::Take { newest } => {
                let ran = if newest {
                    self.results.pop()
                } else {
                    Some(self.results.remove(0))
                };
                if let Some(ran) = ran {
                    self.deliver(ran);
                    self.taken.push(ran);
                }
            }
            Step::TakeAgain => {
                if let Some(ran) = self.taken.last().copied() {
                    self.deliver(ran);
                }
            }
            Step::Lose => {
                let ran = self.results.remove(0);
                self.deliver(Ran {
                    end: WriteEnd::Lost,
                    ..ran
                });
            }
            Step::Wish(wish) => {
                let next = match wish {
                    Wish::Close => Pending::CloseProject,
                    Wish::Open => Pending::OpenProject,
                    Wish::Show => Pending::ProjectOpened(Box::new(ProjectInfo::clone(&self.info))),
                    Wish::Graph => {
                        Pending::ShowGraph(GraphTarget::Open("graphs/other.json".to_owned()))
                    }
                };
                self.step_machine(Event::Wish(next), &mut seen)?;
            }
            Step::CloseRequested => self.step_machine(Event::CloseRequested, &mut seen)?,
            Step::System => {
                self.close_sent = false;
                self.step_machine(Event::CloseRequested, &mut seen)?;
            }
            Step::Answer(answer) => {
                let Some((id, state)) = self.question else {
                    return Ok(seen);
                };
                let answer = match answer {
                    Answer::Save => UnsavedAnswer::Save,
                    Answer::Discard => {
                        // The user drops the changes as the question showed them.
                        self.consent = state;
                        UnsavedAnswer::Discard
                    }
                    Answer::KeepWorking => UnsavedAnswer::Cancel,
                };
                self.step_machine(
                    Event::Answer {
                        question: id,
                        answer,
                    },
                    &mut seen,
                )?;
                // (c) an answer ends its question.
                rule!(
                    self,
                    self.question.is_none_or(|(now, _)| now != id),
                    "(c) the question stayed after its answer"
                );
            }
            Step::StaleAnswer => {
                let stale = self.earlier_questions[0];
                let before = self.leaving.clone();
                self.step_machine(
                    Event::Answer {
                        question: stale,
                        answer: UnsavedAnswer::Discard,
                    },
                    &mut seen,
                )?;
                rule!(
                    self,
                    seen.effects.is_empty() && self.leaving == before,
                    "(c) an answer to an earlier question counted: {:?}",
                    seen.effects
                );
            }
            Step::QuestionGone => {
                if let Some((id, _)) = self.question.take() {
                    self.earlier_questions.push(id);
                }
                self.step_machine(Event::QuestionGone, &mut seen)?;
            }
            Step::StaleAsked => {
                let request = self.requests[0];
                self.step_machine(
                    Event::Asked {
                        request,
                        areas: vec![(Area::Design, SaveState::Saved)],
                    },
                    &mut seen,
                )?;
            }
            Step::FolderChosen => {
                if let Some(task) = self.opening.take() {
                    let project = Box::new(ProjectInfo::clone(&self.info));
                    self.step_machine(Event::Opened { task, project }, &mut seen)?;
                }
            }
            Step::FolderCancelled => self.opening = None,
            Step::StaleOpened => {
                let project = Box::new(ProjectInfo::clone(&self.info));
                self.step_machine(
                    Event::Opened {
                        task: TaskId(u64::MAX),
                        project,
                    },
                    &mut seen,
                )?;
            }
            Step::Tick => self.step_machine(Event::Tick, &mut seen)?,
            Step::OtherAsks => self.other = true,
            Step::OtherAnswered => self.other = false,
            Step::RunStarts => self.running = true,
            Step::RunEnds => {
                self.running = false;
                if std::mem::take(&mut self.asking_about_run) {
                    self.close_sent = true;
                }
            }
            Step::RunKept => self.asking_about_run = false,
        }
        self.check()?;
        Ok(seen)
    }

    /// The rules that hold in every state.
    fn check(&self) -> Result<(), String> {
        // (c) one question at a time.
        rule!(
            self,
            u8::from(self.question.is_some())
                + u8::from(self.other)
                + u8::from(self.asking_about_run)
                <= 1,
            "(c) two questions on screen"
        );
        rule!(
            self,
            self.question.is_some() == self.leaving.asking().is_some(),
            "(c) the question on screen and the machine disagree"
        );
        if let Some(doc) = &self.doc {
            let shown = doc.shown();
            let queued: Vec<u32> = self
                .queue
                .iter()
                .filter(|write| write.doc == doc.id)
                .map(|write| write.rev)
                .collect();
            let true_disk = self.disk.get(&doc.id).copied();
            let true_outlook = queued.last().copied().or(true_disk);
            let unseen = self.results.iter().any(|ran| ran.doc == doc.id);
            match doc.status() {
                Status::Saved => rule!(
                    self,
                    true_disk == Some(shown) && queued.is_empty(),
                    "(a) saved is shown, but the disk holds {true_disk:?} of {shown} \
                     (under way: {queued:?})"
                ),
                Status::Saving => rule!(
                    self,
                    unseen || true_outlook == Some(shown),
                    "(a) saving is shown, but the writes under way end with {true_outlook:?}, \
                     not {shown}"
                ),
                Status::Unsaved => {
                    let open = unseen || self.lost || doc.saves.disk() == Disk::Unknown;
                    rule!(
                        self,
                        open || true_outlook != Some(shown),
                        "(a) unsaved is shown, but the disk will hold {shown}"
                    );
                }
            }
        }
        Ok(())
    }

    /// (e) a second tick with nothing changed does nothing; a tick with no write under way
    /// and no question on screen leaves nothing waiting.
    fn check_ticks(&self) -> Result<(), String> {
        if self.closed {
            return Ok(());
        }
        let mut once = self.clone();
        once.story.push("Tick (check)".to_owned());
        once.play(Step::Tick)?;
        if once.closed {
            return Ok(());
        }
        let before = once.leaving.clone();
        let again = once.play(Step::Tick)?;
        rule!(
            once,
            again.effects.is_empty() && once.leaving == before,
            "(e) a second tick with nothing changed did something: {:?}",
            again.effects
        );
        if !once.writing() && !once.on_screen() {
            rule!(
                once,
                !once.leaving.waits(),
                "(e) nothing is under way and no question is open, but the window waits"
            );
        }
        Ok(())
    }
}

/// A project to show, from the fake core.
fn project_info(test: &str) -> Rc<ProjectInfo> {
    let scratch = common::scratch_folder(test);
    let text = |en: &str, de: &str| LocalizedText {
        en: en.to_owned(),
        de: de.to_owned(),
    };
    let core = FakeCore::builder()
        .template(TemplateInfo {
            id: "tiny".to_owned(),
            title: text("Tiny network", "Kleines Netz"),
            summary: text("Learns a pattern.", "Lernt ein Muster."),
            explanation: text("A small example.", "Ein kleines Beispiel."),
            own_text: false,
            difficulty: Difficulty::Beginner,
        })
        .build();
    let folder = scratch.join("project");
    let request = NewProject {
        template: "tiny".to_owned(),
        folder: folder.clone(),
        name: "Beta".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    core.create_project(&request, &TaskContext::detached())
        .unwrap();
    Rc::new(core.open_project(&folder).unwrap())
}

/// Plays every sequence of steps that can happen, up to `depth` steps after `start`;
/// returns the number of sequences, or the first broken rule.
fn every_sequence(start: &World, depth: usize, steps: &[Step]) -> Result<u64, String> {
    start.check_ticks()?;
    if depth == 0 || start.closed {
        return Ok(1);
    }
    let mut count = 0;
    let mut ended_here = true;
    for &step in steps {
        if !start.can(step) {
            continue;
        }
        ended_here = false;
        let mut next = start.clone();
        next.play(step)?;
        count += every_sequence(&next, depth - 1, steps)?;
    }
    if ended_here {
        count += 1;
    }
    Ok(count)
}

/// The world after `prefix`, played with every check.
fn after(info: &Rc<ProjectInfo>, prefix: &[Step]) -> World {
    let mut world = World::new(info.clone());
    for &step in prefix {
        assert!(
            world.can(step),
            "{step:?} can happen after {:?}",
            world.story
        );
        if let Err(broken) = world.play(step) {
            panic!("{broken}");
        }
    }
    world
}

/// The depth of the enumeration from each start.
const DEPTH: usize = 5;

/// The starts of the enumeration: the document as read, and the states that the critical
/// orders of events pass through (a save under way, two saves under way, a question open,
/// a save for leaving under way, a write that ran but was not seen yet).
fn starts() -> Vec<Vec<Step>> {
    use Step::*;
    vec![
        vec![],
        vec![Edit],
        vec![Edit, Save],
        vec![Edit, Save, Undo],
        vec![Edit, Save, Edit, Save],
        vec![Edit, Save, Undo, Save, Redo],
        vec![Edit, CloseRequested],
        vec![Edit, Save, Undo, CloseRequested, Answer(self::Answer::Save)],
        vec![Edit, Save, Run { works: true }],
        vec![Edit, Wish(self::Wish::Open)],
        vec![Edit, Wish(self::Wish::Open), Answer(self::Answer::Discard)],
        vec![RunStarts],
        vec![Edit, RunStarts, CloseRequested],
        vec![
            Edit,
            CloseRequested,
            Answer(self::Answer::Discard),
            RunStarts,
        ],
    ]
}

#[test]
fn every_kind_of_event_has_steps() {
    for kind in Kind::ALL {
        assert!(!steps_for(*kind).is_empty(), "no step plays {kind:?}");
    }
    let alphabet = alphabet();
    for kind in Kind::ALL {
        for step in steps_for(*kind) {
            assert!(alphabet.contains(&step));
        }
    }
}

#[test]
fn every_sequence_up_to_the_depth_keeps_every_rule() {
    let info = project_info("saving-machine-every");
    let steps = alphabet();
    take_seen();
    let mut total = 0;
    for prefix in starts() {
        let start = after(&info, &prefix);
        match every_sequence(&start, DEPTH, &steps) {
            Ok(count) => {
                println!("{count} sequences of up to {DEPTH} steps after {prefix:?}");
                total += count;
            }
            Err(broken) => panic!("{broken}"),
        }
    }
    println!(
        "{total} sequences in all, over an alphabet of {} steps",
        steps.len()
    );
    let seen = take_seen();
    let missing: Vec<Kind> = seen
        .iter()
        .filter(|(_, count)| *count == 0)
        .map(|(kind, _)| *kind)
        .collect();
    assert!(
        missing.is_empty(),
        "kinds of events never played: {missing:?}"
    );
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

/// How many long sequences each seed plays, and how long they are.
const LONG_SEQUENCES: usize = 3000;
const LONG_LENGTH: usize = 60;

#[test]
fn long_sequences_from_fixed_seeds_keep_every_rule() {
    let info = project_info("saving-machine-long");
    let steps = alphabet();
    take_seen();
    for seed in [0x9E37_79B9_7F4A_7C15_u64, 0xD1B5_4A32_D192_ED03] {
        let mut dice = Dice(seed);
        for number in 0..LONG_SEQUENCES {
            let mut world = World::new(info.clone());
            world
                .story
                .push(format!("sequence {number} of seed {seed:#x}"));
            for _ in 0..LONG_LENGTH {
                let possible: Vec<Step> = steps
                    .iter()
                    .copied()
                    .filter(|step| world.can(*step))
                    .collect();
                let step = possible[dice.below(possible.len())];
                if let Err(broken) = world.play(step).and_then(|_| world.check_ticks()) {
                    panic!("{broken}");
                }
                if world.closed {
                    break;
                }
            }
        }
    }
    let missing: Vec<Kind> = take_seen()
        .into_iter()
        .filter(|(_, count)| *count == 0)
        .map(|(kind, _)| kind)
        .collect();
    assert!(
        missing.is_empty(),
        "kinds of events never played: {missing:?}"
    );
}

/// An order of events that once went wrong, step by step.
#[test]
fn an_undo_while_a_save_runs_is_never_saved_and_closing_asks() {
    use Step::*;
    let info = project_info("saving-machine-undo");
    let mut world = after(&info, &[Edit, Save, Undo]);
    assert_eq!(world.doc.as_ref().unwrap().status(), Status::Unsaved);
    world.play(CloseRequested).unwrap();
    assert!(world.question.is_some(), "closing asks");
    world.play(Answer(self::Answer::Save)).unwrap();
    for step in [
        Run { works: true },
        Run { works: true },
        Take { newest: false },
        Take { newest: false },
        Tick,
        System,
    ] {
        world.play(step).unwrap();
    }
    assert!(world.closed);
    assert_eq!(
        world.disk.get(&1),
        Some(&0),
        "the disk holds what was shown"
    );
}

#[test]
fn two_writes_of_one_state_are_told_apart() {
    use Step::*;
    let info = project_info("saving-machine-twice");
    // Two writes of revision 1 under way: one by the user, one for leaving.
    let mut world = after(&info, &[Edit, Save, Undo, Save, Redo, CloseRequested]);
    assert!(world.question.is_some());
    world.play(Answer(self::Answer::Save)).unwrap();
    // The first write of revision 1 works, the others still run: the window stays.
    world.play(Run { works: true }).unwrap();
    world.play(Take { newest: false }).unwrap();
    world.play(Tick).unwrap();
    assert!(!world.close_sent && !world.closed);
    // The write of revision 0 works, the last write of revision 1 fails: not saved.
    world.play(Run { works: true }).unwrap();
    world.play(Run { works: false }).unwrap();
    world.play(Take { newest: true }).unwrap();
    world.play(Take { newest: true }).unwrap();
    world.play(Tick).unwrap();
    assert!(
        !world.close_sent && !world.closed,
        "the save for leaving failed"
    );
    assert_eq!(world.doc.as_ref().unwrap().status(), Status::Unsaved);
}

/// A run goes on and a question waits: without a rule of its own, nothing unsaved and no
/// write under way would let the window close, and the run would be lost without a word.
#[test]
fn a_run_keeps_the_window_open_behind_a_question_and_is_asked_about_after_it() {
    use Step::*;
    let info = project_info("saving-machine-run");
    let mut world = after(&info, &[RunStarts, OtherAsks]);
    let seen = world.play(CloseRequested).unwrap();
    assert_eq!(
        seen.effects,
        [
            Effect::CancelClose,
            Effect::AnswerFirst {
                waiting: Waiting::Path,
                say: true
            }
        ]
    );
    world.play(OtherAnswered).unwrap();
    let seen = world.play(CloseRequested).unwrap();
    assert_eq!(seen.effects, [Effect::CancelClose, Effect::AskAboutRuns]);
    // The run has stopped: the window closes as it was asked.
    world.play(RunEnds).unwrap();
    world.play(System).unwrap();
    assert!(world.closed);
}

#[test]
fn unsaved_changes_are_asked_about_after_the_run() {
    use Step::*;
    let info = project_info("saving-machine-run-unsaved");
    let mut world = after(&info, &[Edit, RunStarts, CloseRequested]);
    assert!(world.asking_about_run && world.question.is_none());
    world.play(RunEnds).unwrap();
    world.play(System).unwrap();
    assert!(world.question.is_some() && !world.closed);
}

#[test]
fn keeping_the_window_for_a_run_ends_an_earlier_answer_to_drop_the_changes() {
    use Step::*;
    let info = project_info("saving-machine-run-kept");
    let mut world = after(
        &info,
        &[
            Edit,
            CloseRequested,
            Answer(self::Answer::Discard),
            RunStarts,
            System,
            RunKept,
            RunEnds,
        ],
    );
    world.play(CloseRequested).unwrap();
    assert!(world.question.is_some(), "the changes are asked about anew");
    assert!(!world.closed);
}

/// Another graph takes the place of the open one the way another project does. That way is
/// played here and left out of the enumeration, which it would only make longer.
#[test]
fn another_graph_takes_the_place_only_saved_or_after_the_answer() {
    use Step::*;
    let info = project_info("saving-machine-graph");
    let first = |world: &World| world.doc.as_ref().map(|doc| doc.id);
    let shown = first(&World::new(info.clone()));

    let read = after(&info, &[Wish(self::Wish::Graph)]);
    assert_ne!(first(&read), shown, "nothing to ask about");

    let asked = after(&info, &[Edit, Wish(self::Wish::Graph)]);
    assert!(asked.question.is_some(), "asked first");
    assert_eq!(first(&asked), shown);

    let stayed = [
        Edit,
        Wish(self::Wish::Graph),
        Answer(self::Answer::KeepWorking),
    ];
    assert_eq!(first(&after(&info, &stayed)), shown);

    let dropped = [Edit, Wish(self::Wish::Graph), Answer(self::Answer::Discard)];
    assert_ne!(first(&after(&info, &dropped)), shown);

    let mut saved = vec![Edit, Wish(self::Wish::Graph), Answer(self::Answer::Save)];
    assert_eq!(first(&after(&info, &saved)), shown, "the save is under way");
    saved.extend([Run { works: true }, Take { newest: false }, Tick]);
    assert_ne!(first(&after(&info, &saved)), shown);

    let mut failed = vec![Edit, Wish(self::Wish::Graph), Answer(self::Answer::Save)];
    failed.extend([Run { works: false }, Take { newest: false }, Tick]);
    assert_eq!(
        first(&after(&info, &failed)),
        shown,
        "not saved, so it stays"
    );
}
