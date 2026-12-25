//! The thread of a job that tries a model out: it drives the worker, checks every piece of
//! the answer and passes it on.
//!
//! The job never waits for the worker without a deadline from
//! [`WorkerTimes`](crate::WorkerTimes): the greeting, every piece of the answer, the stop
//! after a cancel request and the end of its process each have one. When one passes, the
//! worker is ended with every process it started. Nothing is written anywhere, so a job
//! that is cancelled is cancelled, whatever the worker still says.

use crate::{
    CoreError, Failure, JobEnd,
    job::Feed,
    protocol::{Request, TryOutJob, WorkerMessage, cancel_line, encode_line},
    request::{greeted, message_of, wrong_answer},
    service::never,
    tokens::Tokens,
    train_job::WorkerSettings,
    try_out::{Answer, TryOutOutput},
    worker_process::{Inbox, Input, Wait, WorkerProcess},
    worker_rules::{cap_limits, diagnosis, text_budget},
};
use easylabs_ir::{ClassName, MAX_JSON_BYTES, SCHEMA_VERSION};
use std::sync::mpsc::SyncSender;

/// Everything a job that tries a model out needs, prepared and checked by the core.
#[derive(Debug)]
pub(crate) struct TryPlan {
    pub(crate) job: TryOutJob,
    /// What the tokens of the model stand for.
    pub(crate) tokens: Tokens,
    /// The names of the classes, if the model answers with some.
    pub(crate) classes: Vec<ClassName>,
}

/// Runs the job `plan` to its end.
pub(crate) fn run(
    plan: TryPlan,
    settings: &WorkerSettings,
    inputs: &Inbox,
    readers: SyncSender<Input>,
    feed: &Feed,
) -> JobEnd {
    let limits = plan.job.limits;
    let folders = settings.folders.with(&plan.job.project, ".");
    match drive(plan, settings, inputs, readers, feed) {
        Ok(end) => end,
        Err(error) => JobEnd::Failed(diagnosis(Failure::from(&error), &limits, &folders)),
    }
}

/// The next message of the worker, or none once the job was asked to stop.
fn next(
    inputs: &Inbox,
    wait: &Wait,
    settings: &WorkerSettings,
    worker: &mut WorkerProcess,
) -> Result<Option<WorkerMessage>, CoreError> {
    match wait.receive(inputs) {
        None => Err(wait.timeout()),
        Some(Input::Cancel) => Ok(None),
        Some(input) => message_of(input, &settings.times, worker, &never).map(Some),
    }
}

/// Starts the worker, gives it the order and passes its answer on. Whatever way this ends,
/// the worker is ended with it, as it is dropped.
fn drive(
    plan: TryPlan,
    settings: &WorkerSettings,
    inputs: &Inbox,
    readers: SyncSender<Input>,
    feed: &Feed,
) -> Result<JobEnd, CoreError> {
    let TryPlan {
        job,
        tokens,
        classes,
    } = plan;
    let limits = job.limits;
    let times = settings.times;
    let mut answer = Answer::new(tokens, classes, job.settings.length);
    let order = encode_line(&Request::TryOut {
        schema_version: SCHEMA_VERSION,
        job,
    })?;
    let mut worker = WorkerProcess::start(
        &settings.program,
        cap_limits(&limits.worker),
        MAX_JSON_BYTES,
        text_budget(&limits),
        readers,
    )?;
    let greeting = Wait::within(times.greeting, "did not greet");
    match next(inputs, &greeting, settings, &mut worker)? {
        None => return Ok(JobEnd::Cancelled),
        Some(first) => greeted(first, &limits)?,
    }
    worker.send(&order)?;
    let reason = loop {
        // Reading the checkpoint and computing one token each have to fit into the silence.
        let silence = Wait::silence_while(times.silence, "tries the model out");
        match next(inputs, &silence, settings, &mut worker)? {
            None => {
                stop(inputs, settings, &mut worker);
                return Ok(JobEnd::Cancelled);
            }
            Some(WorkerMessage::Tried { piece }) => feed.output(answer.piece(piece)?),
            Some(WorkerMessage::TriedOut { end }) => break answer.end(end)?,
            Some(WorkerMessage::Failure { failure }) => return Err(CoreError::Worker(failure)),
            Some(_) => return Err(wrong_answer("try out")),
        }
    };
    feed.output(TryOutOutput::End { reason });
    worker.close_input();
    if worker.wait_for_exit(times.exit).is_none() {
        worker.kill();
    }
    Ok(JobEnd::Finished)
}

/// Tells the worker to stop and gives it [`WorkerTimes::cancel`](crate::WorkerTimes::cancel)
/// to end by itself, so that it lets go of a graphics card in order; then it is ended. What
/// it still writes is read and dropped.
fn stop(inputs: &Inbox, settings: &WorkerSettings, worker: &mut WorkerProcess) {
    let _ = worker.send(&cancel_line());
    worker.close_input();
    let stopping = Wait::within(settings.times.cancel, "did not stop");
    while let Some(input) = stopping.receive(inputs) {
        if matches!(input, Input::Closed { .. }) {
            break;
        }
    }
    worker.kill();
}
