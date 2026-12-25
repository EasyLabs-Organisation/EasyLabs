//! What the area Design tells the rest of the window: what happened to the graph, and the
//! graph as it is now with the outcome of its last check.
//!
//! The tasks of the lessons ask exactly this ([`easylabs_learn::AppState`]): whether the
//! graph has a node of a block, and whether its last check passed. The area writes into a
//! [`DesignSignals`]; whoever holds a clone of it reads, without reaching into the area.

use easylabs_ir::{BlockId, Graph};
use easylabs_learn::{AppState, AskedChecks};
use std::sync::{Arc, Mutex, PoisonError};

/// Something that happened in the area Design, in the order it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesignEvent {
    /// A graph was opened (read from its file).
    GraphOpened {
        /// Its path in the project.
        path: String,
    },
    /// A node of `block` was put into the graph (from the block search, the palette of the
    /// window, by pasting or duplicating).
    BlockInserted {
        /// The block of the new node.
        block: BlockId,
    },
    /// A check of the graph as it is now ended; `passed` if it found no problem.
    CheckFinished {
        /// Whether the check found nothing.
        passed: bool,
        /// How many problems the graph has: those it found, and what the graph lacks besides.
        problems: usize,
    },
    /// The graph was saved.
    GraphSaved {
        /// Its path in the project.
        path: String,
    },
    /// The graph was closed (the project closed or another graph opened).
    GraphClosed,
}

/// The most events kept for readers that do not drain them; older ones are dropped.
const MAX_EVENTS: usize = 256;

#[derive(Debug, Default)]
struct Inner {
    events: Vec<DesignEvent>,
    graph: Option<Arc<Graph>>,
    /// The outcome of the last check of the graph as it is now; `None` after a change.
    check: Option<bool>,
    /// The checks the user asked for: how many ended, and the outcome of the last if it
    /// was of the graph as it is now.
    asked: AskedChecks,
}

/// The signals of the area Design: events and the current graph. Cheap to clone; all
/// clones share the same signals.
#[derive(Debug, Clone, Default)]
pub struct DesignSignals {
    inner: Arc<Mutex<Inner>>,
}

impl DesignSignals {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds `event`.
    pub(crate) fn push(&self, event: DesignEvent) {
        let mut inner = self.inner();
        if inner.events.len() >= MAX_EVENTS {
            inner.events.remove(0);
        }
        inner.events.push(event);
    }

    /// Notes the graph as it is now; a changed graph has no check outcome until the next
    /// check ends.
    pub(crate) fn set_graph(&self, graph: Option<Arc<Graph>>) {
        let mut inner = self.inner();
        let same = match (&inner.graph, &graph) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if !same {
            inner.check = None;
            inner.asked.last = None;
        }
        inner.graph = graph;
    }

    /// Notes the outcome of a check of the graph as it is now.
    pub(crate) fn set_check(&self, passed: Option<bool>) {
        self.inner().check = passed;
    }

    /// Notes that a check the user asked for ended with `passed`, for the graph as it is
    /// now.
    pub(crate) fn asked_check_ended(&self, passed: bool) {
        let mut inner = self.inner();
        inner.asked.ended += 1;
        inner.asked.last = Some(passed);
    }

    /// Takes every event that happened since the last call.
    pub fn drain(&self) -> Vec<DesignEvent> {
        std::mem::take(&mut self.inner().events)
    }

    /// The graph and the outcome of its last check, as the lessons ask for them.
    pub fn facts(&self) -> DesignFacts {
        let inner = self.inner();
        DesignFacts {
            graph: inner.graph.clone(),
            check: inner.check,
            asked: inner.asked,
        }
    }
}

/// The graph open in the area Design and whether its last check passed: an answer to the
/// questions of the lessons about the graph.
#[derive(Debug, Clone, Default)]
pub struct DesignFacts {
    /// The graph as it is now, if one is open.
    pub graph: Option<Arc<Graph>>,
    /// Whether the last check of the graph as it is now passed, whoever started it.
    pub check: Option<bool>,
    /// The checks the user asked for.
    pub asked: AskedChecks,
}

impl AppState for DesignFacts {
    fn current_graph(&self) -> Option<&Graph> {
        self.graph.as_deref()
    }

    fn graph_check(&self) -> Option<bool> {
        self.check
    }

    fn checks_asked(&self) -> Option<AskedChecks> {
        self.graph.as_ref().map(|_| self.asked)
    }

    fn finished_runs(&self) -> Option<u64> {
        None
    }

    fn recent_commands(&self) -> Vec<String> {
        Vec::new()
    }
}
