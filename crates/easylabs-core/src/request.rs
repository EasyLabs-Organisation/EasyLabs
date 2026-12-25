//! Orders to a worker with one answer: the devices, the blocks, a check, an evaluation. Each
//! starts a worker of its own under its cap, waits a bounded time for the answer and ends the
//! worker. The answer to a short order has one time limit; an evaluation may take as long as
//! its data needs, as long as the worker keeps reporting how far it is.

use crate::{
    CoreError, Failure, KnownFolders, WorkerTimes,
    protocol::{
        AdapterMatrix, BlockSummary, BlockVerdict, CheckSummary, DeviceSummary, GraphProblem,
        ParamSummary, PortSummary, Request, WorkerMessage, decode_line, encode_line,
    },
    text::{clean_text, shown_value},
    train_job::WorkerSettings,
    worker_process::{Inbox, Input, Wait, WorkerProcess, describe_exit, inbox},
    worker_rules::{bounded_error, cap_limits, diagnosis, shown_fault, text_budget},
};
use easylabs_ir::{
    BlockId, EngineInfo, Limits, MAX_JSON_BYTES, NodeId, SCHEMA_VERSION, check_identifier,
};
use std::{
    collections::BTreeSet,
    sync::mpsc::{self, RecvTimeoutError, SyncSender},
    thread,
    time::{Duration, Instant},
};

/// How often a wait for a worker looks whether its order was cancelled.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// Sends `request` to a new worker with the cap of `limits` and returns its answer, which is
/// any message but the greeting. A failure of the worker is [`CoreError::Worker`]; every
/// error, also one before the worker runs, is cleaned and bounded as it is formatted
/// ([`bounded_error`]).
///
/// The worker has [`WorkerTimes::greeting`](crate::WorkerTimes::greeting) to greet and
/// [`WorkerTimes::answer`](crate::WorkerTimes::answer) to answer; afterwards it is ended
/// with every process it started, whatever it does. Once `cancelled` says so, the order
/// ends at once, also while its worker is being started; the worker and every process it
/// started are ended aside, without a wait.
pub(crate) fn ask(
    settings: &WorkerSettings,
    folders: &KnownFolders,
    limits: &Limits,
    request: &Request,
    cancelled: &dyn Fn() -> bool,
) -> Result<WorkerMessage, CoreError> {
    // What reaches the caller of a short order is bounded in one place, as it is formatted,
    // with the folders of `folders` named before.
    let times = &settings.times;
    asked(settings, limits, request, cancelled, |inputs, worker| {
        let answering = Wait::within(times.answer, "did not answer the order");
        answer_of(next_message(inputs, &answering, times, worker, cancelled)?)
    })
    .map_err(|error| bounded_error(error, limits, folders))
}

/// Sends `request`, an order that may take long, to a new worker as [`ask`] does and returns
/// its answer. `doing` says for a message what the worker does with it. The order has no time
/// limit of its own: it goes on as long as the worker reports within
/// [`WorkerTimes::silence`](crate::WorkerTimes::silence), from the order to the first line
/// and between two lines. `follow` gets the parts done and the parts there are of every
/// report; an error of it ends the order.
pub(crate) fn ask_long(
    settings: &WorkerSettings,
    folders: &KnownFolders,
    limits: &Limits,
    request: &Request,
    doing: &'static str,
    cancelled: &dyn Fn() -> bool,
    follow: &mut dyn FnMut(u64, u64) -> Result<(), CoreError>,
) -> Result<WorkerMessage, CoreError> {
    let times = &settings.times;
    asked(settings, limits, request, cancelled, |inputs, worker| {
        loop {
            let silence = Wait::silence_while(times.silence, doing);
            match next_message(inputs, &silence, times, worker, cancelled)? {
                WorkerMessage::Progress { done, total } => follow(done, total)?,
                message => return answer_of(message),
            }
        }
    })
    .map_err(|error| bounded_error(error, limits, folders))
}

/// Checks that `message`, the first one of a worker, greets as this version of the protocol
/// asks, under the limits `limits`.
pub(crate) fn greeted(message: WorkerMessage, limits: &Limits) -> Result<(), CoreError> {
    match message {
        WorkerMessage::Hello {
            schema_version,
            engine,
        } if schema_version == SCHEMA_VERSION && usable_engine(&engine, limits) => Ok(()),
        WorkerMessage::Failure { failure } => Err(CoreError::Worker(failure)),
        _ => Err(CoreError::WorkerProtocol {
            detail: "its first line is not a greeting of this protocol version".to_owned(),
        }),
    }
}

/// `message` as the answer to an order: a failure of the worker is an error, and so is a line
/// that is no answer.
fn answer_of(message: WorkerMessage) -> Result<WorkerMessage, CoreError> {
    match message {
        WorkerMessage::Failure { failure } => Err(CoreError::Worker(failure)),
        WorkerMessage::Hello { .. }
        | WorkerMessage::Event { .. }
        | WorkerMessage::Progress { .. }
        | WorkerMessage::Tried { .. } => Err(CoreError::WorkerProtocol {
            detail: "it did not answer the order".to_owned(),
        }),
        answer => Ok(answer),
    }
}

/// Starts a worker, sends it `request` and returns what `answer` reads from it, without the
/// bound on its errors.
fn asked(
    settings: &WorkerSettings,
    limits: &Limits,
    request: &Request,
    cancelled: &dyn Fn() -> bool,
    answer: impl FnOnce(&Inbox, &mut WorkerProcess) -> Result<WorkerMessage, CoreError>,
) -> Result<WorkerMessage, CoreError> {
    let line = encode_line(request)?;
    let (inputs, sender, _) = inbox();
    let mut worker = start_unless(settings, limits, sender, cancelled)?;
    let times = &settings.times;
    let answer = (|| {
        let greeting = Wait::within(times.greeting, "did not greet");
        let first = next_message(&inputs, &greeting, times, &mut worker, cancelled)?;
        greeted(first, limits)?;
        worker.send(&line)?;
        answer(&inputs, &mut worker)
    })();
    if cancelled() {
        end_aside(worker);
    } else {
        worker.close_input();
        if worker.wait_for_exit_unless(times.exit, cancelled).is_none() {
            worker.kill();
        }
    }
    answer
}

/// The error of an order that was cancelled; the caller, who cancelled it, says so.
fn cancelled_order() -> CoreError {
    CoreError::WorkerProtocol {
        detail: "the order was cancelled".to_owned(),
    }
}

/// Starts the worker of an order, unless the order is `cancelled` first. Starting a process
/// is a call of the system that cannot be interrupted and that can take seconds on a busy
/// machine, so it runs in a thread of its own and a cancel does not wait for it. A worker
/// whose order was cancelled while it started is taken by nobody and ended as it is dropped.
fn start_unless(
    settings: &WorkerSettings,
    limits: &Limits,
    sender: SyncSender<Input>,
    cancelled: &dyn Fn() -> bool,
) -> Result<WorkerProcess, CoreError> {
    if cancelled() {
        return Err(cancelled_order());
    }
    // A start that did not happen is a failed start, whatever kept it from happening.
    let not_started = |detail: &str| CoreError::WorkerStart {
        program: settings.program.program.display().to_string(),
        detail: detail.to_owned(),
    };
    let (done, started) = mpsc::sync_channel(1);
    let program = settings.program.clone();
    let (caps, tail) = (cap_limits(&limits.worker), text_budget(limits));
    thread::Builder::new()
        .name("worker-start".to_owned())
        .spawn(move || {
            let _ = done.send(WorkerProcess::start(
                &program,
                caps,
                MAX_JSON_BYTES,
                tail,
                sender,
            ));
        })
        .map_err(|error| not_started(&format!("no thread could start it: {error}")))?;
    loop {
        match started.recv_timeout(LOOK_AGAIN) {
            Ok(worker) => return worker,
            Err(RecvTimeoutError::Timeout) if cancelled() => return Err(cancelled_order()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(not_started("the thread that started it ended without it"));
            }
        }
    }
}

/// Ends `worker` of a cancelled order with every process it started, in a thread of its
/// own: nobody waits for how it ended, and the order ends at once. Without a thread the
/// worker is ended here, as it is dropped.
fn end_aside(worker: WorkerProcess) {
    let _ = thread::Builder::new()
        .name("worker-end".to_owned())
        .spawn(move || drop(worker));
}

/// Whether the worker names its engine in a way that can be shown.
fn usable_engine(engine: &EngineInfo, limits: &Limits) -> bool {
    let usable = |text: &str| {
        !text.is_empty() && text.len() <= text_budget(limits) && !text.chars().any(char::is_control)
    };
    usable(&engine.name) && usable(&engine.version)
}

/// The next message of the worker, before the deadline of `wait` and unless the order is
/// `cancelled` first.
fn next_message(
    inputs: &Inbox,
    wait: &Wait,
    times: &WorkerTimes,
    worker: &mut WorkerProcess,
    cancelled: &dyn Fn() -> bool,
) -> Result<WorkerMessage, CoreError> {
    let input = receive_unless(inputs, wait, cancelled).ok_or_else(|| wait.timeout())?;
    message_of(input, times, worker, cancelled)
}

/// The message `input` holds; anything else that reaches the core from a worker is an error,
/// and so is a request to cancel. For the end of its output the error says how the worker
/// ended, which is waited for unless the order is `cancelled` first.
pub(crate) fn message_of(
    input: Input,
    times: &WorkerTimes,
    worker: &mut WorkerProcess,
    cancelled: &dyn Fn() -> bool,
) -> Result<WorkerMessage, CoreError> {
    match input {
        Input::Line(bytes) => decode_line(&bytes).map_err(|detail| {
            let shown = clean_text(&String::from_utf8_lossy(&bytes), false, 120);
            CoreError::WorkerProtocol {
                detail: format!("{detail}; the line begins with \"{shown}\""),
            }
        }),
        Input::TooLong => Err(CoreError::WorkerProtocol {
            detail: format!("a line of its output is longer than {MAX_JSON_BYTES} bytes"),
        }),
        Input::ReadFailed(detail) => Err(CoreError::WorkerProtocol { detail }),
        Input::Cancel => Err(cancelled_order()),
        Input::Closed { partial } => {
            if let Some(ended) = worker.ended_by_cap() {
                return Err(ended);
            }
            let status = worker
                .wait_for_exit_unless(times.exit, cancelled)
                .or_else(|| worker.kill());
            let mut status = describe_exit(status);
            if partial {
                status.push_str(", in the middle of a line");
            }
            let tail = worker.error_tail_unless(times.exit, cancelled);
            Err(CoreError::WorkerExited {
                status,
                tail: if tail.is_empty() {
                    String::new()
                } else {
                    format!(": {tail}")
                },
            })
        }
    }
}

/// The next input from `inputs` before the deadline of `wait`, looking every
/// [`LOOK_AGAIN`] whether the order is `cancelled`; then the input is [`Input::Cancel`].
/// None once the deadline has passed; once the deadline is reached, it takes the one look
/// of [`Wait::receive`] into what the worker has already written. A queue without senders
/// counts as the end of the worker's output.
fn receive_unless(inputs: &Inbox, wait: &Wait, cancelled: &dyn Fn() -> bool) -> Option<Input> {
    loop {
        if cancelled() {
            return Some(Input::Cancel);
        }
        let Some(left) = wait
            .deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
        else {
            return wait.receive(inputs);
        };
        if let Some(input) = inputs.receive_within(left.min(LOOK_AGAIN)) {
            return Some(input);
        }
    }
}

/// The devices of an answer, with every text made safe to show: the folders of `folders`
/// named, then cleaned and bounded.
pub(crate) fn devices_of(
    answer: WorkerMessage,
    limits: &Limits,
    folders: &KnownFolders,
) -> Result<Vec<DeviceSummary>, CoreError> {
    let budget = text_budget(limits);
    match answer {
        WorkerMessage::Devices { devices } => Ok(devices
            .into_iter()
            .map(|device| DeviceSummary {
                name: clean_text(&folders.name(&device.name), false, budget),
                ..device
            })
            .collect()),
        _ => Err(wrong_answer("devices")),
    }
}

/// The blocks of an answer, with every text made safe to show: the folders of `folders`
/// named, then cleaned and bounded.
pub(crate) fn blocks_of(
    answer: WorkerMessage,
    limits: &Limits,
    folders: &KnownFolders,
) -> Result<Vec<BlockSummary>, CoreError> {
    let budget = text_budget(limits);
    let clean = |text: &str| clean_text(&folders.name(text), false, budget);
    let clean_port = |port: &PortSummary| PortSummary {
        name: clean(&port.name),
        summary: clean(&port.summary),
        from_batch: port.from_batch,
    };
    match answer {
        WorkerMessage::Blocks { blocks } => Ok(blocks
            .into_iter()
            .map(|block| BlockSummary {
                id: BlockId::new(clean(block.id.as_str())),
                kind: clean(&block.kind),
                title: clean(&block.title),
                summary: clean(&block.summary),
                source: clean(&block.source),
                file: block.file.map(|file| clean(&file)),
                origin: block.origin.map(|id| BlockId::new(clean(id.as_str()))),
                inputs: block.inputs.iter().map(clean_port).collect(),
                outputs: block.outputs.iter().map(clean_port).collect(),
                verdict: match block.verdict {
                    BlockVerdict::Rejected { file, line, column } => BlockVerdict::Rejected {
                        file: file.map(|file| clean(&file)),
                        line,
                        column,
                    },
                    other => other,
                },
                params: block
                    .params
                    .into_iter()
                    .map(|param| ParamSummary {
                        name: clean(&param.name),
                        kind: clean(&param.kind),
                        default: param.default.as_ref().map(shown_value),
                        summary: clean(&param.summary),
                    })
                    .collect(),
                refuses_tokens: block.refuses_tokens,
                problem: block
                    .problem
                    .map(|failure| diagnosis(failure, limits, folders)),
                fault: block
                    .fault
                    .and_then(|fault| shown_fault(fault, limits, folders)),
            })
            .collect()),
        _ => Err(wrong_answer("blocks")),
    }
}

/// The result of a check of an answer about a graph with the nodes `of_graph`, with every text
/// made safe to show: the folders of `folders` named, then cleaned and bounded.
///
/// An answer about a node the graph does not have, or about one twice, does not belong to the
/// order. An output whose name is no identifier or whose type is too long to show is left out.
pub(crate) fn check_of(
    answer: WorkerMessage,
    of_graph: &BTreeSet<NodeId>,
    limits: &Limits,
    folders: &KnownFolders,
) -> Result<CheckSummary, CoreError> {
    let budget = text_budget(limits);
    let clean = |text: &str| clean_text(&folders.name(text), false, budget);
    let WorkerMessage::Checked { report } = answer else {
        return Err(wrong_answer("check"));
    };
    let told: BTreeSet<&NodeId> = report.nodes.iter().map(|known| &known.node).collect();
    if told.len() != report.nodes.len() || !told.iter().all(|node| of_graph.contains(*node)) {
        return Err(wrong_answer("check"));
    }
    let nodes = report.nodes.into_iter().map(|mut known| {
        known.outputs.retain(|name, kind| {
            check_identifier(name, limits.graph.max_identifier_bytes).is_ok()
                && kind.to_string().len() <= budget
        });
        known
    });
    let problems = report.problems.into_iter().map(|problem| {
        let failure = diagnosis(problem.failure, limits, folders);
        let values = problem.values.iter().map(|(name, value)| {
            let value = clean_text(&folders.name(value), true, budget);
            (clean(name), value)
        });
        GraphProblem {
            values: values.collect(),
            failure: Failure {
                node: failure.node.filter(|node| of_graph.contains(node)),
                ..failure
            },
        }
    });
    Ok(CheckSummary {
        outputs: report.outputs.iter().map(|output| clean(output)).collect(),
        device: report.device.map(|device| clean(&device)),
        adapter_matrices: report
            .adapter_matrices
            .into_iter()
            .map(|matrix| AdapterMatrix {
                parameter: clean(&matrix.parameter),
                ..matrix
            })
            .collect(),
        nodes: nodes.collect(),
        problems: problems.collect(),
        ..report
    })
}

/// The error for a line that belongs to another order than `order`.
pub(crate) fn wrong_answer(order: &str) -> CoreError {
    CoreError::WorkerProtocol {
        detail: format!("its answer does not belong to the order \"{order}\""),
    }
}
