//! What the window "Try it" knows: the runs with a checkpoint, what their models take as an
//! input, which one or two of them answer, the input, the settings and the answers.

use super::answer::{Answer, Happened};
use super::form::{Form, Setting};
use crate::areas::{in_free_profile, training_jobs};
use crate::names::ListedRuns;
use crate::{AreaContext, ShellRequest};
use easylabs_api::CommandSpec;
use easylabs_workbench::{
    CoreFailure, JobId, Msg, ProjectInfo, RunId, RunState, RunSummary, Shell, TaskHandle, TaskId,
    TaskPoll, TryOutCheckpoint, TryOutExample, TryOutModel, TryOutRequest, TryOutSettings, WbError,
    cli_line,
};
use std::path::PathBuf;
use std::sync::Arc;

/// The command of the command line that does what this window does.
const COMMAND: &str = "try";

/// Something read in the background.
pub(super) enum Load<T> {
    Loading(TaskHandle<T>),
    Ready(T),
    Failed(CoreFailure),
}

impl<T> Load<T> {
    /// Takes the result if it is there.
    fn poll(&mut self) {
        let Self::Loading(handle) = self else {
            return;
        };
        match handle.poll() {
            TaskPoll::Running(_) => {}
            TaskPoll::Done(Ok(value)) => *self = Self::Ready(value),
            TaskPoll::Done(Err(failure)) => *self = Self::Failed(failure),
            TaskPoll::Cancelled | TaskPoll::Collected => {
                *self = Self::Failed(WbError::Cancelled.into());
            }
        }
    }

    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            Self::Loading(_) | Self::Failed(_) => None,
        }
    }

    fn cancel(&self, task: Option<TaskId>) -> bool {
        match self {
            Self::Loading(handle) if task.is_none_or(|task| handle.id() == task) => {
                handle.cancel();
                true
            }
            _ => false,
        }
    }
}

/// The runs of the project and the commands of the command line.
pub(super) struct Runs {
    /// The runs with a checkpoint, the newest first.
    pub usable: Vec<RunSummary>,
    /// Whether the project has any run.
    pub any: bool,
    commands: Vec<CommandSpec>,
}

/// One of the two models beside each other.
#[derive(Default)]
pub(super) struct Side {
    /// The run whose model answers.
    pub run: Option<RunId>,
    /// The checkpoint by its name; `None` for the last one.
    pub checkpoint: Option<String>,
    /// The answer to the last question.
    pub answer: Option<Answer>,
}

/// Everything the window knows about the open project.
#[derive(Default)]
struct OfProject {
    folder: PathBuf,
    runs: Option<Load<Runs>>,
    models: Vec<(RunId, Load<TryOutModel>)>,
}

/// The state of the window.
#[derive(Default)]
pub(super) struct TryOutState {
    project: Option<OfProject>,
    /// The runs to choose from with their names, once they are read.
    pub listed: ListedRuns,
    /// Whether the window was open the last time.
    open: bool,
    /// The jobs that trained a run when the window was last looked at.
    training: Vec<JobId>,
    /// Whether one of them ended since the runs were read.
    run_ended: bool,
    /// The one or two models; the second is used while [`Self::beside`] is set.
    pub sides: [Side; 2],
    /// Whether a second model answers beside the first.
    pub beside: bool,
    /// The input.
    pub input: String,
    /// Whether the person wrote the input; otherwise it is an example, and another model
    /// brings its own.
    pub written: bool,
    /// The run whose model is asked once by itself, as soon as it can be: the person came from
    /// this run to see what its model answers. It is forgotten once they choose or write
    /// something, and where a model is only asked by a click.
    pub asks_itself: Option<RunId>,
    /// The settings of the answer.
    pub form: Option<Form>,
    /// Whether the answers are to come into view in the next frame. It is asked for once at
    /// a time, so that the person can scroll away while an answer arrives.
    pub show_answers: bool,
    /// The window, to be drawn again when a piece of an answer arrives.
    window: Option<egui::Context>,
}

impl TryOutState {
    /// Looks at everything that happened since the last frame, and starts reading what is
    /// missing. Returns at once.
    pub fn follow(&mut self, ctx: &mut AreaContext<'_>) {
        let folder = ctx
            .state
            .project
            .as_ref()
            .map(|session| session.info.folder.clone());
        if self.project.as_ref().map(|project| &project.folder) != folder.as_ref() {
            // Nothing of another project stays; its answers stop.
            self.leave();
            *self = Self {
                project: folder.map(|folder| OfProject {
                    folder,
                    ..OfProject::default()
                }),
                form: self.form.take(),
                window: self.window.take(),
                ..Self::default()
            };
        }
        let language = ctx.texts.language();
        self.form
            .get_or_insert_with(|| Form::new(language))
            .speak(language);
        if !ctx.state.try_out_open {
            if self.open {
                self.leave();
            }
            self.open = false;
            return;
        }
        if !self.open {
            self.open = true;
            // Runs may have come or gone on since the window was last open.
            self.read_again();
        }
        if let Some(run) = ctx.state.try_out_run.take() {
            // The window may have been open since before the run was made or went on: among what
            // was read then it is missing, and another run would answer in its place.
            self.read_again();
            let side = &mut self.sides[0];
            if side.run.as_ref() != Some(&run) {
                side.checkpoint = None;
            }
            side.run = Some(run.clone());
            // Of an input of their own only the person says when it is asked.
            self.asks_itself = (!self.written).then_some(run);
        }
        self.read(ctx);
        self.ask_by_itself(ctx);
        self.follow_training(ctx);
        self.follow_answers(ctx);
    }

    /// Reads the runs again once a training ended while there was nothing to try out: the
    /// window stands open beside Train and would go on saying that there is no model. With a
    /// model in it nothing is read, so that nobody is interrupted while they write.
    fn follow_training(&mut self, ctx: &AreaContext<'_>) {
        let training = training_jobs(ctx.services.core.as_ref());
        self.run_ended |= self.training.iter().any(|job| !training.contains(job));
        self.training = training;
        let Some(nothing) = self.known_runs().map(|runs| runs.usable.is_empty()) else {
            return;
        };
        if std::mem::take(&mut self.run_ended) && nothing {
            self.read_again();
            self.read(ctx);
        }
    }

    /// Remembers the window, which is drawn again when a piece of an answer arrives.
    pub fn remember_window(&mut self, window: &egui::Context) {
        if self.window.is_none() {
            self.window = Some(window.clone());
        }
    }

    /// Asks the model of [`Self::asks_itself`] once it can be asked, so that whoever came to see
    /// what it answers sees that without another click.
    fn ask_by_itself(&mut self, ctx: &AreaContext<'_>) {
        if self.asks_itself.is_none() {
            return;
        }
        // A training has the computer for itself, and in the free profile nothing runs that the
        // person did not ask for.
        let only_by_a_click =
            in_free_profile(ctx) || !training_jobs(ctx.services.core.as_ref()).is_empty();
        // Another run stands there if the one the person came from has nothing to try out.
        if only_by_a_click || self.sides[0].run != self.asks_itself {
            self.asks_itself = None;
            return;
        }
        let model = self.model_of(0);
        let has_example = model.is_some_and(|model| !model.examples.is_empty());
        if has_example && self.can_ask() {
            self.asks_itself = None;
            self.ask(ctx);
        }
    }

    /// Stops everything under way; what is there stays.
    fn leave(&mut self) {
        self.asks_itself = None;
        for answer in self
            .sides
            .iter_mut()
            .filter_map(|side| side.answer.as_mut())
        {
            answer.abandon();
        }
        if let Some(project) = &mut self.project {
            if let Some(runs) = &project.runs {
                runs.cancel(None);
            }
            for (_, model) in &project.models {
                model.cancel(None);
            }
            project
                .models
                .retain(|(_, model)| matches!(model, Load::Ready(_)));
        }
    }

    /// Forgets the runs `gone`, which were deleted: their models answer no more, and in the place
    /// of a chosen one comes the newest that is still there. With none, what is shown of the runs
    /// may be old, such as their checkpoints. Either way it is read again.
    pub fn runs_removed(&mut self, gone: &[RunId]) {
        for side in &mut self.sides {
            // The answer may be one of the run chosen before.
            let answer = &mut side.answer;
            if let Some(mut answer) = answer.take_if(|known| gone.contains(&known.question.run)) {
                answer.abandon();
            }
            if side.run.take_if(|run| gone.contains(run)).is_some() {
                side.checkpoint = None;
            }
        }
        self.asks_itself.take_if(|run| gone.contains(run));
        self.read_again();
    }

    /// Lets the runs and what their models take be read again.
    pub fn read_again(&mut self) {
        if let Some(project) = &mut self.project {
            project.runs = None;
            project.models.clear();
        }
    }

    /// Lets what the model of `run` takes be read again.
    pub fn read_model_again(&mut self, run: &RunId) {
        if let Some(project) = &mut self.project {
            project.models.retain(|(known, _)| known != run);
        }
    }

    /// The runs, as far as they are read.
    pub fn runs(&self) -> Option<&Load<Runs>> {
        self.project.as_ref()?.runs.as_ref()
    }

    /// The runs, once they are read.
    pub fn known_runs(&self) -> Option<&Runs> {
        self.runs()?.ready()
    }

    /// What the model of `run` takes, as far as it is read.
    pub fn model(&self, run: &RunId) -> Option<&Load<TryOutModel>> {
        let project = self.project.as_ref()?;
        project
            .models
            .iter()
            .find(|(known, _)| known == run)
            .map(|(_, model)| model)
    }

    /// The model of the first or the second side, once it is read.
    pub fn model_of(&self, side: usize) -> Option<&TryOutModel> {
        self.model(self.sides.get(side)?.run.as_ref()?)?.ready()
    }

    /// The sides in use.
    pub fn used(&self) -> usize {
        if self.beside { 2 } else { 1 }
    }

    /// The checkpoint a side uses.
    pub fn checkpoint_of(&self, side: usize) -> Option<&TryOutCheckpoint> {
        let model = self.model_of(side)?;
        match &self.sides.get(side)?.checkpoint {
            Some(name) => model.checkpoints.iter().find(|known| known.name == *name),
            None => model.checkpoints.last(),
        }
    }

    /// Whether one of the models in use cannot be asked, for a reason that stands where the
    /// models are chosen.
    pub fn needs_another_model(&self) -> bool {
        (0..self.used()).any(|side| {
            let run = self.sides.get(side).and_then(|side| side.run.as_ref());
            match run.and_then(|run| self.model(run)) {
                Some(Load::Failed(_)) => true,
                Some(Load::Ready(_)) => self.checkpoint_of(side).is_none(),
                Some(Load::Loading(_)) | None => false,
            }
        })
    }

    /// Puts a second model beside the first, or takes it away. The second one starts as the
    /// first checkpoint of the same run, to be compared with its end.
    pub fn set_beside(&mut self, beside: bool) {
        self.beside = beside;
        if !beside {
            self.sides[1] = Side::default();
            return;
        }
        let run = self.sides[0].run.clone();
        let first = self
            .model_of(0)
            .and_then(|model| model.checkpoints.first())
            .map(|checkpoint| checkpoint.name.clone());
        self.sides[1] = Side {
            run,
            checkpoint: first,
            answer: None,
        };
    }

    /// Reads what is needed and not there yet.
    fn read(&mut self, ctx: &AreaContext<'_>) {
        let Some(session) = &ctx.state.project else {
            return;
        };
        let info = &session.info;
        let Some(project) = &mut self.project else {
            return;
        };
        let runs = project.runs.get_or_insert_with(|| read_runs(info, ctx));
        runs.poll();
        let Load::Ready(runs) = runs else {
            return;
        };
        let files = runs.usable.iter().map(|run| run.run.as_str());
        self.listed.follow(files, ctx.texts);
        for (_, model) in &mut project.models {
            model.poll();
        }
        let usable = |run: &RunId| runs.usable.iter().any(|known| known.run == *run);
        for side in self.sides.iter_mut().take(if self.beside { 2 } else { 1 }) {
            if !side.run.as_ref().is_some_and(usable) {
                side.checkpoint = None;
                side.run = runs.usable.first().map(|newest| newest.run.clone());
            }
            let Some(run) = &side.run else {
                continue;
            };
            let mut models = project.models.iter();
            let known = models.find(|(known, _)| known == run);
            if let Some(model) = known.and_then(|(_, model)| model.ready()) {
                // In the place of a chosen checkpoint that was deleted comes the last one.
                let is_there = |name: &str| model.checkpoints.iter().any(|at| at.name == name);
                side.checkpoint.take_if(|name| !is_there(name));
            } else if known.is_none() {
                let model = read_model(info, run, ctx);
                project.models.push((run.clone(), model));
            }
        }
        self.propose();
    }

    /// Puts an example of the first model into the input, as long as the person has not
    /// written one.
    fn propose(&mut self) {
        let Some(model) = self.model_of(0).filter(|_| !self.written) else {
            return;
        };
        let known = |example: &TryOutExample| example.input == self.input;
        if model.examples.iter().any(known) {
            return;
        }
        self.input = model
            .examples
            .first()
            .map(|example| example.input.clone())
            .unwrap_or_default();
    }

    /// Whether an answer has not ended.
    pub fn is_answering(&self) -> bool {
        self.sides
            .iter()
            .filter_map(|side| side.answer.as_ref())
            .any(Answer::is_under_way)
    }

    /// Whether the question can be asked now: every model in use is read and has a
    /// checkpoint, there is an input, the settings can be used, and no answer is under way.
    pub fn can_ask(&self) -> bool {
        !self.input.is_empty()
            && !self.is_answering()
            && self.settings().is_some()
            && (0..self.used()).all(|side| self.checkpoint_of(side).is_some())
    }

    /// The settings; `None` while one of them cannot be used.
    pub fn settings(&self) -> Option<TryOutSettings> {
        self.form.as_ref()?.settings()
    }

    /// Gives the input to every model in use, with the same settings and the same seed.
    pub fn ask(&mut self, ctx: &AreaContext<'_>) {
        if !self.can_ask() {
            return;
        }
        let Some(settings) = self.settings() else {
            return;
        };
        for side in 0..self.used() {
            let answer =
                self.model_of(side)
                    .zip(self.checkpoint_of(side))
                    .map(|(model, checkpoint)| {
                        let question = TryOutRequest {
                            run: model.run.clone(),
                            checkpoint: Some(checkpoint.name.clone()),
                            prompt: self.input.clone(),
                            settings,
                        };
                        Answer::ask(question, model, ctx)
                    });
            if let Some(side) = self.sides.get_mut(side) {
                side.answer = answer;
            }
        }
        self.show_answers = true;
    }

    /// Lets the answer of the first or the second model go on where the length that was set ended
    /// it.
    pub fn go_on(&mut self, side: usize, ctx: &AreaContext<'_>) {
        let side = self.sides.get_mut(side);
        if let Some(answer) = side.and_then(|side| side.answer.as_mut()) {
            answer.go_on(ctx);
        }
    }

    /// Asks every answer under way to stop; says so if one ended at once.
    pub fn stop(&mut self, ctx: &mut AreaContext<'_>) {
        for answer in self
            .sides
            .iter_mut()
            .filter_map(|side| side.answer.as_mut())
        {
            if answer.is_under_way() {
                answer.stop();
                if !answer.is_under_way() {
                    announce(Happened::Stopped, answer, &self.listed, ctx);
                }
            }
        }
    }

    /// Cancels the background task `task` if this window started it.
    pub fn cancel_task(&mut self, task: TaskId) -> bool {
        for answer in self
            .sides
            .iter_mut()
            .filter_map(|side| side.answer.as_mut())
        {
            if answer.is_started_by(task) {
                answer.stop();
                return true;
            }
        }
        let Some(project) = &self.project else {
            return false;
        };
        let runs = project.runs.as_ref();
        runs.is_some_and(|runs| runs.cancel(Some(task)))
            || project
                .models
                .iter()
                .any(|(_, model)| model.cancel(Some(task)))
    }

    /// The line of the command line that gives `answer`; `None` if the core lists no such
    /// command. Only what differs from the defaults of the command is named.
    pub fn command(&self, answer: &Answer) -> Option<Result<String, WbError>> {
        let project = self.project.as_ref()?;
        let runs = project.runs.as_ref()?.ready()?;
        let spec = runs.commands.iter().find(|spec| spec.id == COMMAND)?;
        let question = &answer.question;
        let mut args = vec![
            ("project".to_owned(), project.folder.display().to_string()),
            ("run".to_owned(), question.run.as_str().to_owned()),
            ("input".to_owned(), question.prompt.clone()),
        ];
        // Only a finished run gets no later checkpoint; of any other the last one is named.
        let finished = runs
            .usable
            .iter()
            .any(|run| run.run == question.run && run.state == RunState::Finished);
        let default = answer.last && finished;
        if let Some(checkpoint) = question.checkpoint.as_ref().filter(|_| !default) {
            args.push(("checkpoint".to_owned(), checkpoint.clone()));
        }
        for setting in Setting::ALL {
            if setting.is_set(&question.settings) {
                let value = setting.argument(&question.settings);
                args.push((setting.name().replace('_', "-"), value));
            }
        }
        Some(cli_line(spec, &args, Shell::native()))
    }

    /// Takes what arrived of the answers and says how they ended.
    fn follow_answers(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(window) = &self.window else {
            return;
        };
        for side in &mut self.sides {
            let Some(answer) = &mut side.answer else {
                continue;
            };
            let nothing_yet = answer.is_empty();
            let happened = answer.poll(window);
            // The first piece and the end may stand below what is in view.
            self.show_answers |= happened.is_some() || (nothing_yet && !answer.is_empty());
            if let Some(happened) = happened {
                announce(happened, answer, &self.listed, ctx);
            }
        }
    }
}

/// Says to a screen reader, and in the status bar, how `answer` of one of the runs `listed` ended.
fn announce(happened: Happened, answer: &Answer, listed: &ListedRuns, ctx: &mut AreaContext<'_>) {
    let key = match happened {
        Happened::Finished if answer.is_cut() => "try_out.announce.cut",
        Happened::Finished => "try_out.announce.finished",
        Happened::Stopped => "try_out.announce.stopped",
        Happened::Refused => "try_out.announce.refused",
        Happened::Failed => "try_out.announce.failed",
    };
    let run = listed.name(answer.question.run.as_str(), ctx.texts);
    let text = ctx.texts.format(key, &[("run", &run)]);
    ctx.request(ShellRequest::Announce(text));
}

/// Reads the runs of `project` and the commands of the command line.
fn read_runs(project: &ProjectInfo, ctx: &AreaContext<'_>) -> Load<Runs> {
    let project = project.clone();
    let core = Arc::clone(&ctx.services.core);
    Load::Loading(
        ctx.tasks
            .spawn(Msg::new("task.try_out_runs"), true, move |task| {
                let mut runs = core.runs_for(&project, task)?;
                let any = !runs.is_empty();
                runs.reverse();
                runs.retain(|run| run.has_checkpoint && run.state != RunState::Damaged);
                Ok(Runs {
                    usable: runs,
                    any,
                    commands: core.commands(),
                })
            }),
    )
}

/// Reads what the model of `run` takes as an input.
fn read_model(project: &ProjectInfo, run: &RunId, ctx: &AreaContext<'_>) -> Load<TryOutModel> {
    let project = project.clone();
    let run = run.clone();
    let core = Arc::clone(&ctx.services.core);
    Load::Loading(
        ctx.tasks
            .spawn(Msg::new("task.try_out_model"), true, move |task| {
                core.try_out_model(&project, &run, task)
            }),
    )
}
