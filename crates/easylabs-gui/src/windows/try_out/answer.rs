//! One answer of a model: what was asked, the job that answers, and what arrived so far.

use crate::AreaContext;
use easylabs_workbench::{
    Core, CoreFailure, JobEnd, JobMessage, JobTicket, LocalizedText, Msg, TaskHandle, TaskId,
    TaskPoll, TryOutChance, TryOutInput, TryOutModel, TryOutOutput, TryOutRequest, TryOutSettings,
    WbError,
};
use std::sync::Arc;

/// A job that answers. It is stopped when it goes out of use before it ended: when the
/// window is closed, another project is opened, the program ends, or nobody waits for it any
/// more by the time it was started.
pub(crate) struct Job {
    core: Arc<dyn Core>,
    ticket: JobTicket,
    ended: bool,
}

impl Job {
    /// Asks the job to stop; its end still arrives.
    fn cancel(&self) {
        // A job that is not known any more has ended by itself.
        let _ = self.core.cancel_job(self.ticket.job);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if !self.ended {
            self.cancel();
        }
    }
}

/// How far an answer is.
pub(crate) enum Progress {
    /// The core checks the input and starts the worker.
    Starting(TaskHandle<Job>),
    /// The pieces arrive.
    Answering(Job),
    /// It was asked to stop and has not ended yet.
    Stopping(Job),
    /// It is complete.
    Finished,
    /// It was stopped; what arrived before stays.
    Stopped,
    /// The input was refused; nothing was computed.
    Refused(CoreFailure),
    /// It broke off; what arrived before stays.
    Failed(CoreFailure),
}

/// What happened to an answer, for the announcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Happened {
    Finished,
    Stopped,
    Refused,
    Failed,
}

/// One position of an answer made of tokens.
pub(crate) struct Position {
    /// The token that was chosen.
    pub chosen: TryOutChance,
    /// The most likely tokens, the likeliest first.
    pub best: Vec<TryOutChance>,
    /// Where the text of the answer ends with this token, in bytes.
    end: usize,
}

/// Whether an input of this kind and what the model answers are one text. Otherwise both are names
/// or numbers with a space between them.
pub(super) fn is_text(input: &TryOutInput) -> bool {
    matches!(input, TryOutInput::Text | TryOutInput::Characters { .. })
}

/// What is said about the built-in blocks if the checkpoint was not written with those that
/// answer, as far as that can be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OtherBlocks {
    /// The earlier revision `written` wrote the checkpoint, `current` answers.
    Earlier { written: u32, current: u32 },
    /// Which revision wrote the checkpoint cannot be told; `current` answers.
    Unknown { current: u32 },
}

/// One answer.
pub(crate) struct Answer {
    /// What was asked. The checkpoint is always named.
    pub question: TryOutRequest,
    /// The number of steps of the checkpoint.
    pub step: u64,
    /// The right answer according to the data, if the input is one of its examples.
    pub right: Option<LocalizedText>,
    /// Whether the checkpoint was the last one of the run.
    pub last: bool,
    /// Whether the input and the answer are one text ([`is_text`]).
    pub runs_on: bool,
    /// How many tokens were asked for at first. It goes on by as many each time.
    stretch: u32,
    /// How far it is.
    pub progress: Progress,
    /// What is to be said about the built-in blocks that wrote the checkpoint.
    pub other_blocks: Option<OtherBlocks>,
    /// The text so far.
    pub text: String,
    /// The tokens so far.
    pub positions: Vec<Position>,
    /// The position whose probabilities are shown.
    pub shown: usize,
    /// The classes: how many there are, and the most likely ones.
    pub classes: Option<(u32, Vec<TryOutChance>)>,
}

impl Answer {
    /// Asks `question` of `model` in the background. `question` names the checkpoint.
    pub fn ask(question: TryOutRequest, model: &TryOutModel, ctx: &AreaContext<'_>) -> Self {
        let place = model
            .checkpoints
            .iter()
            .position(|known| Some(&known.name) == question.checkpoint.as_ref());
        let right = model
            .examples
            .iter()
            .find(|example| example.input == question.prompt)
            .and_then(|example| example.answer.clone());
        Self {
            step: place
                .and_then(|place| model.checkpoints.get(place))
                .map_or(0, |checkpoint| checkpoint.step),
            last: place.is_some_and(|place| place + 1 == model.checkpoints.len()),
            runs_on: is_text(&model.input),
            stretch: question.settings.length,
            right,
            progress: start(&question, ctx),
            question,
            other_blocks: None,
            text: String::new(),
            positions: Vec::new(),
            shown: 0,
            classes: None,
        }
    }

    /// Whether the answer has not ended.
    pub fn is_under_way(&self) -> bool {
        matches!(
            self.progress,
            Progress::Starting(_) | Progress::Answering(_) | Progress::Stopping(_)
        )
    }

    /// Whether it ended only because it is as long as was asked for: a model that writes text
    /// never stops by itself, so its last word may be a begun one.
    pub fn is_cut(&self) -> bool {
        let is_written = self.runs_on && !self.positions.is_empty();
        is_written && matches!(self.progress, Progress::Finished)
    }

    /// Whether it can go on from there; the longest answer cannot.
    pub fn can_go_on(&self) -> bool {
        self.is_cut() && self.question.settings.length < TryOutSettings::MAX_LENGTH
    }

    /// Lets it go on by as many tokens as were asked for at first. A longer answer to the same
    /// question begins as this one does: what is there stays, and the question goes on being the
    /// one that gives the whole answer.
    pub fn go_on(&mut self, ctx: &AreaContext<'_>) {
        if !self.can_go_on() {
            return;
        }
        let length = &mut self.question.settings.length;
        *length = length
            .saturating_add(self.stretch)
            .min(TryOutSettings::MAX_LENGTH);
        self.progress = start(&self.question, ctx);
    }

    /// Takes the token at the place `index`, whose text is `piece`. Once the answer went on, the
    /// first ones come again. Should one of them be another token now, for example because a
    /// graphics card rounds differently, the answer is the new one from there on.
    fn take(&mut self, index: u32, piece: &str, chosen: TryOutChance, best: Vec<TryOutChance>) {
        let at = usize::try_from(index).unwrap_or(usize::MAX);
        if let Some(known) = self.positions.get(at) {
            if known.chosen.id == chosen.id {
                return;
            }
            let before = at.checked_sub(1).and_then(|at| self.positions.get(at));
            self.text.truncate(before.map_or(0, |before| before.end));
            self.positions.truncate(at);
        }
        self.text.push_str(piece);
        self.positions.push(Position {
            chosen,
            best,
            end: self.text.len(),
        });
    }

    /// Whether nothing of the answer has arrived.
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() && self.classes.is_none()
    }

    /// Whether it was asked to stop and has not ended.
    pub fn is_stopping(&self) -> bool {
        matches!(self.progress, Progress::Stopping(_))
    }

    /// Whether the task `task` starts this answer.
    pub fn is_started_by(&self, task: TaskId) -> bool {
        matches!(&self.progress, Progress::Starting(handle) if handle.id() == task)
    }

    /// Asks the answer to stop. What arrived stays, and what is still on its way arrives.
    pub fn stop(&mut self) {
        self.progress = match std::mem::replace(&mut self.progress, Progress::Stopped) {
            // The job, should it still start, stops when its ticket is dropped.
            Progress::Starting(handle) => {
                handle.cancel();
                Progress::Stopped
            }
            Progress::Answering(job) => {
                job.cancel();
                Progress::Stopping(job)
            }
            other => other,
        };
    }

    /// Ends the answer now, without waiting for the job to say so.
    pub fn abandon(&mut self) {
        self.stop();
        if self.is_stopping() {
            self.progress = Progress::Stopped;
        }
    }

    /// Takes what arrived since the last call. Returns at once; `window` is drawn again
    /// whenever a further piece arrives.
    pub fn poll(&mut self, window: &egui::Context) -> Option<Happened> {
        if let Progress::Starting(handle) = &self.progress {
            match handle.poll() {
                TaskPoll::Running(_) => return None,
                TaskPoll::Done(Ok(job)) => {
                    let window = window.clone();
                    job.ticket
                        .feed
                        .set_waker(Arc::new(move || window.request_repaint()));
                    self.progress = Progress::Answering(job);
                }
                TaskPoll::Done(Err(failure)) => {
                    self.progress = Progress::Refused(failure);
                    return Some(Happened::Refused);
                }
                TaskPoll::Cancelled | TaskPoll::Collected => {
                    self.progress = Progress::Stopped;
                    return Some(Happened::Stopped);
                }
            }
        }
        let (Progress::Answering(job) | Progress::Stopping(job)) = &self.progress else {
            return None;
        };
        let arrived = job.ticket.feed.poll();
        let mut ended = None;
        for message in arrived {
            match message {
                JobMessage::Output(TryOutOutput::EarlierBlocks { written, current }) => {
                    self.other_blocks = Some(OtherBlocks::Earlier { written, current });
                }
                JobMessage::Output(TryOutOutput::UnknownBlocks { current }) => {
                    self.other_blocks = Some(OtherBlocks::Unknown { current });
                }
                JobMessage::Output(TryOutOutput::Token {
                    index,
                    text,
                    chosen,
                    best,
                }) => self.take(index, &text, chosen, best),
                JobMessage::Output(TryOutOutput::Classes { count, best }) => {
                    self.classes = Some((count, best));
                }
                // The end of the job follows.
                JobMessage::Output(TryOutOutput::End { .. })
                | JobMessage::Event(_)
                | JobMessage::Machine(_) => {}
                JobMessage::Ended(end) => ended = Some(end),
            }
        }
        let end = ended?;
        if let Progress::Answering(job) | Progress::Stopping(job) = &mut self.progress {
            job.ended = true;
        }
        let (progress, happened) = match end {
            JobEnd::Finished => (Progress::Finished, Happened::Finished),
            JobEnd::Cancelled => (Progress::Stopped, Happened::Stopped),
            JobEnd::Failed(failure) => (Progress::Failed(failure), Happened::Failed),
        };
        self.progress = progress;
        Some(happened)
    }
}

/// Starts the job of `question` in a background task: the core reads the run and the
/// checkpoint before it answers.
fn start(question: &TryOutRequest, ctx: &AreaContext<'_>) -> Progress {
    let Some(session) = &ctx.state.project else {
        return Progress::Stopped;
    };
    let project = session.info.clone();
    let question = question.clone();
    let core = Arc::clone(&ctx.services.core);
    Progress::Starting(
        ctx.tasks
            .spawn(Msg::new("task.try_out_start"), true, move |task| {
                let ticket = core.try_out(&project, &question)?;
                let job = Job {
                    core,
                    ticket,
                    ended: false,
                };
                if task.is_cancelled() {
                    // Dropping the job stops it.
                    return Err(WbError::Cancelled.into());
                }
                Ok(job)
            }),
    )
}
