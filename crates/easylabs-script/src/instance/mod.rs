//! A script ready to run as a block: one loaded script on a thread of its own, with the
//! settings of one use.

mod layer;
mod reference;
mod rules;

use crate::contract::{Defined, Entry};
use crate::dispatch::Allowance;
use crate::error::{Fault, Report, ScriptError};
use crate::host::Host;
use crate::protocol::Context;
use crate::value::Value;
use easylabs_api::{BlockError, BlockKind, Ops, Reevaluate};
use std::cell::{Cell, RefCell};

/// A script built as a block of one kind.
///
/// It implements every block trait of [`easylabs_api`]; the one of its kind works, the
/// others refuse with [`BlockError::Unsupported`]. Every failure of the script reaches the
/// caller as [`BlockError::Source`] with line, column and a message that starts with the
/// `EL-SCRIPT` code; [`ScriptInstance::last_error`] holds the full [`ScriptError`].
///
/// Dropping the instance ends its thread, or leaves it to the next instance of the same factory
/// ([`ScriptBlock::factory`](crate::ScriptBlock::factory)).
#[derive(Debug)]
pub struct ScriptInstance {
    host: Host,
    kind: BlockKind,
    defined: Defined,
    last_error: RefCell<Option<ScriptError>>,
    /// The largest rate of the last run a schedule was computed again for, by its number of
    /// steps.
    largest_rate: Cell<Option<(u64, f64)>>,
}

impl ScriptInstance {
    pub(crate) fn new(host: Host, kind: BlockKind, defined: Defined) -> Self {
        Self {
            host,
            kind,
            defined,
            last_error: RefCell::new(None),
            largest_rate: Cell::new(None),
        }
    }

    /// The kind of block the script was compiled as.
    pub fn kind(&self) -> BlockKind {
        self.kind
    }

    /// The error of the last call that failed, with its full report.
    pub fn last_error(&self) -> Option<ScriptError> {
        self.last_error.borrow().clone()
    }

    /// Notes `error` as the last error and returns it as the error of a block.
    fn fail(&self, error: ScriptError) -> BlockError {
        let block = BlockError::from(error.clone());
        *self.last_error.borrow_mut() = Some(error);
        block
    }

    /// Refuses a call of a trait that is not the one of the script's kind.
    fn require_kind(&self, kind: BlockKind) -> Result<(), BlockError> {
        if self.kind == kind {
            return Ok(());
        }
        Err(self.fail(Fault::WrongKind.with(Report::new(
            format!(
                "the script was compiled as a {}, but is used as a {kind}",
                self.kind
            ),
            "compile the script as the kind of block it is used as",
        ))))
    }

    /// Calls a function of the script, taking from the allowance of the call of the block
    /// method it is part of.
    fn run(
        &self,
        ops: Option<&mut dyn Ops>,
        reevaluate: Option<&mut Reevaluate<'_>>,
        entry: &Entry,
        args: Vec<Value>,
        (context, allowance): (Context, &mut Allowance),
    ) -> Result<Value, BlockError> {
        self.host
            .call(ops, reevaluate, entry.name, args, (context, allowance))
            .map_err(|error| self.fail(error))
    }

    /// Calls a function of the script that only describes types, as a call of a block
    /// method of its own; it has no tensor operations and so keeps no state.
    fn describe(&self, entry: &Entry, args: Vec<Value>) -> Result<Value, BlockError> {
        let mut allowance = self.host.allowance();
        self.run(
            None,
            None,
            entry,
            args,
            (Context::default(), &mut allowance),
        )
    }

    /// Keeps the states a call of a block method wrote, once all of it succeeded. A call
    /// that fails on the way keeps none.
    fn keep(&self, ops: &mut dyn Ops, allowance: Allowance) -> Result<(), BlockError> {
        self.host
            .commit(ops, allowance)
            .map_err(|error| self.fail(error))
    }

    /// Passes on a converted result, noting a failed conversion as the last error.
    fn checked<T>(&self, result: Result<T, ScriptError>) -> Result<T, BlockError> {
        result.map_err(|error| self.fail(error))
    }
}

/// The context of a call that computes with tensors.
fn with_tensors() -> Context {
    Context {
        tensors: true,
        ..Context::default()
    }
}
