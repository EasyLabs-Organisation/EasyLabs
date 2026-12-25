//! What a session and its tensor operations share, and what the operations keep beyond a
//! step.

use crate::tensor::Stored;
use easylabs_api::Generator;
use std::{
    cell::{Cell, RefCell, RefMut},
    collections::BTreeMap,
};

/// When the operations of a step are recorded for derivatives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Recorded {
    /// From the first starting point of the step on. Nothing that is computed before it can
    /// be derived, so recording it would only cost time and memory.
    FromWatch,
    /// All of them.
    Always,
    /// None of them: a starting point and a derivation are refused.
    Never,
}

/// What a session and its tensor operations share while a block computes.
///
/// A block reaches the operations only as `&mut dyn Ops`. The session that called the block
/// still has to say who is computing, and whether derivatives are recorded, also from
/// inside a function it handed to the block. Both sides therefore hold this.
#[derive(Debug)]
pub(crate) struct Control {
    recorded: Cell<Recorded>,
    block: RefCell<String>,
    /// While an optimizer evaluates the loss again: what the operations keep for that
    /// evaluation in place of their own.
    probe: RefCell<Option<Kept>>,
}

impl Control {
    /// Operations are recorded as `recorded` says, and no block is named yet.
    pub(super) fn new(recorded: Recorded) -> Self {
        Self {
            recorded: Cell::new(recorded),
            block: RefCell::new(String::new()),
            probe: RefCell::new(None),
        }
    }

    /// Starts an evaluation the optimizer asked for. Until [`Control::end_probe`], the
    /// operations read and change `view` in place of what they keep, which stays as it
    /// is.
    pub fn begin_probe(&self, view: Kept) {
        self.probe.replace(Some(view));
    }

    /// Ends the evaluation [`Control::begin_probe`] started, and forgets what it kept.
    pub fn end_probe(&self) {
        self.probe.replace(None);
    }

    /// What an evaluation the optimizer asked for keeps, while one runs.
    pub(super) fn probe(&self) -> RefMut<'_, Option<Kept>> {
        self.probe.borrow_mut()
    }

    /// Whether derivatives can be asked for: operations are recorded, or will be from the
    /// first starting point on.
    pub fn recording(&self) -> bool {
        self.recorded.get() != Recorded::Never
    }

    /// When operations are recorded.
    pub(super) fn recorded(&self) -> Recorded {
        self.recorded.get()
    }

    /// Turns the recording on, for every operation from now on, or off, and returns whether
    /// derivatives could be asked for before.
    pub fn set_recording(&self, recording: bool) -> bool {
        let recorded = if recording {
            Recorded::Always
        } else {
            Recorded::Never
        };
        self.recorded.replace(recorded) != Recorded::Never
    }

    /// Names the block that computes from now on. The name selects the key space of
    /// [`Ops::state`](easylabs_api::Ops::state) and the stream of
    /// [`Ops::random`](easylabs_api::Ops::random).
    pub fn enter(&self, block: &str) {
        self.block.replace(block.to_owned());
    }

    /// The name of the block that computes.
    pub(super) fn block(&self) -> String {
        self.block.borrow().clone()
    }
}

/// What the operations keep beyond a step: the state of every block and the position of
/// every stream of random numbers.
#[derive(Debug, Clone, Default)]
pub(crate) struct Kept {
    /// The tensors blocks keep, by the name of the block and their key.
    pub states: BTreeMap<(String, String), Stored>,
    /// The generator of every block that drew random numbers, by the name of the block.
    pub generators: BTreeMap<String, Generator>,
}
