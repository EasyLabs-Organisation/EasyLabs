//! The worker process of EasyLabs.
//!
//! The core starts the worker as a child process under a cap and gives it one order on its
//! input, in the line protocol of [`easylabs_core::protocol`]. The worker greets with the
//! name of its engine, reads the order and answers it:
//!
//! * devices: the devices of the engine on this machine;
//! * blocks: the blocks of the engine and the project's own formulas and scripts, each
//!   compiled and put through its acceptance check, or only read while the user has not
//!   allowed the project;
//! * check: a graph, and with a recipe its data and blocks, prepared without training;
//! * train: one segment of a run, reported as events. A cancel line or a closed input
//!   stops it after the current step; it then writes a checkpoint and reports the stop;
//! * evaluate: the loss of a checkpoint of a run on a split of a dataset, without training
//!   and without writing anything;
//! * try out: the answer of a checkpoint of a run to one input, piece by piece, without
//!   training and without writing anything. A cancel line or a closed input stops it before
//!   the next piece;
//! * merge: the model of a run that trained an adapter, with the adapter computed into it.
//!
//! The worker only reads the files the order names, and every one of them is checked
//! against the fingerprint the core recorded. It writes nothing but the checkpoints and the
//! adapter of a segment, or a merged model, into the empty folder the core made for them, and
//! never replaces a file. Each call into the engine is guarded: a panic becomes a failure with
//! a code instead of a crash.
//!
//! While it trains, evaluates or tries a model out, the worker keeps the computer from going to
//! sleep ([`KeepAwake`]). Such a wish belongs to a thread, so the one that computes makes it: it
//! ends with the order, however that ends, and with the process if the core ends the worker. For an
//! export, of which merging is only one step, the core does it. A run that another machine computes
//! has no worker here and lets this computer sleep.
//!
//! On another machine the program is also what starts a run, keeps it going without a
//! connection, tells how far it is and stops it: see [`remote`].
//!
//! The codes of the worker are `EL-WORKER-001` to `EL-WORKER-019` without `EL-WORKER-013`,
//! `EL-WORKER-021`, `EL-WORKER-022` and, for remote runs, `EL-WORKER-030` to `EL-WORKER-035`,
//! see [`codes`]; errors of other crates keep theirs.

#![warn(missing_docs)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod answers;
mod blocks;
mod channel;
mod checkpoint;
pub mod codes;
mod copies;
mod data;
mod evaluate;
mod failure;
mod graph_input;
mod lora;
mod merge;
mod model;
mod preference;
pub mod remote;
mod start;
mod steps;
mod train;
mod try_out;

#[cfg(test)]
mod tests;

use crate::{channel::Output, failure::failure};
use easylabs_api::Engine;
use easylabs_caps::KeepAwake;
use easylabs_core::protocol::{LineRead, Request, WorkerMessage, decode_line, read_line_bounded};
use easylabs_engine::BurnEngine;
use easylabs_ir::{MAX_JSON_BYTES, SCHEMA_VERSION};
use std::io::{BufReader, Read, Write};

/// How the worker ended, as its exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It answered the order: exit code 0.
    Done,
    /// It reported a failure: exit code 1.
    Failed,
    /// The order was not readable, or the core stopped listening: exit code 2.
    Broken,
}

impl Outcome {
    /// The exit code of the process.
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Done => 0,
            Self::Failed => 1,
            Self::Broken => 2,
        }
    }
}

/// Runs the worker: greets on `output`, reads one order from `input` and answers it.
///
/// While it trains or tries a model out, a thread keeps reading `input` for a cancel line; it
/// ends with the input.
pub fn run<R, W>(input: R, output: W) -> Outcome
where
    R: Read + Send + 'static,
    W: Write,
{
    let mut output = Output::new(output);
    let engine = BurnEngine::new();
    let hello = WorkerMessage::Hello {
        schema_version: SCHEMA_VERSION,
        engine: engine.info(),
    };
    if !output.send(&hello) {
        return Outcome::Broken;
    }
    let mut reader = BufReader::new(input);
    let line = match read_line_bounded(&mut reader, MAX_JSON_BYTES) {
        Ok(LineRead::Line(line)) => line,
        Ok(LineRead::TooLong) => {
            return output.fail(&failure(
                codes::PROTOCOL,
                format!("the order is longer than {MAX_JSON_BYTES} bytes"),
            ));
        }
        Ok(LineRead::End { .. }) => return Outcome::Broken,
        Err(error) => {
            return output.fail(&failure(
                codes::PROTOCOL,
                format!("the order could not be read: {error}"),
            ));
        }
    };
    let request: Request = match decode_line(&line) {
        Ok(request) => request,
        Err(detail) => {
            return output.fail(&failure(
                codes::PROTOCOL,
                format!("the order is not readable: {detail}"),
            ));
        }
    };
    let stated = match &request {
        Request::Devices { schema_version }
        | Request::Blocks { schema_version, .. }
        | Request::Check { schema_version, .. }
        | Request::Train { schema_version, .. }
        | Request::Evaluate { schema_version, .. }
        | Request::TryOut { schema_version, .. }
        | Request::Merge { schema_version, .. } => *schema_version,
    };
    if stated != SCHEMA_VERSION {
        return output.fail(&failure(
            codes::PROTOCOL,
            format!(
                "the order states protocol version {stated}, this worker speaks version \
                 {SCHEMA_VERSION}"
            ),
        ));
    }
    match request {
        Request::Devices { .. } => answers::devices(&engine, &mut output),
        Request::Blocks {
            project,
            limits,
            blocks,
            allowed,
            ..
        } => answers::blocks(project.as_deref(), &limits, &blocks, allowed, &mut output),
        Request::Check { check, .. } => answers::check(&check, &mut output),
        Request::Train { job, .. } => {
            let _awake = KeepAwake::begin();
            let cancel = channel::watch_input(reader);
            train::run(&job, &cancel, &mut output)
        }
        Request::Evaluate { job, .. } => {
            let _awake = KeepAwake::begin();
            evaluate::run(&job, &mut output)
        }
        Request::TryOut { job, .. } => {
            let _awake = KeepAwake::begin();
            let cancel = channel::watch_input(reader);
            try_out::run(&job, &cancel, &mut output)
        }
        Request::Merge { job, .. } => merge::run(&job, &mut output),
    }
}
