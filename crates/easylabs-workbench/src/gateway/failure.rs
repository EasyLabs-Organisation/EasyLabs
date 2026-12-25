//! What the core answers when something fails.

use crate::WbError;
use easylabs_api::{EngineError, PlanError, UseError};
use easylabs_ir::{EventError, FormatError, GraphError, NodeId};
use std::fmt;

/// The code of the core for a graph file that someone else changed since it was read. The
/// window asks what to do then, so it has to know this one failure from every other.
const GRAPH_CHANGED: &str = "EL-CORE-028";

/// The same for a recipe file.
const RECIPE_CHANGED: &str = "EL-CORE-029";

/// A failure reported by the [`Core`](crate::Core), with its stable code, its English
/// message and, where the core has one, the typed error behind it.
///
/// The typed error lets the interface show the failure at its place (a node, an input, a
/// field of the recipe) and in the language of the user; the message is what stands under
/// "technical details".
#[derive(Debug, Clone, PartialEq)]
pub struct CoreFailure {
    /// The stable code, for example `EL-API-232`.
    pub code: String,
    /// The English message of the error.
    pub message: String,
    /// The typed error, as far as the core has one. Boxed, so that every `Result` with a
    /// failure stays small.
    pub detail: Box<FailureDetail>,
    /// The code of what lies behind the failure, if the core names it: for a run that goes on
    /// on another machine, why there is no connection to it. The interface explains it too.
    pub cause: Option<String>,
}

/// The typed error behind a [`CoreFailure`].
#[derive(Debug, Clone, PartialEq)]
pub enum FailureDetail {
    /// The graph cannot be planned.
    Plan(PlanError),
    /// The graph file is broken.
    Graph(GraphError),
    /// A block cannot be used as asked.
    Use(UseError),
    /// The engine refused or failed.
    Engine(EngineError),
    /// A file of the project does not have its format.
    Format(FormatError),
    /// The event log of a run is damaged.
    Event(EventError),
    /// The worker process reported an error; where it knows the node, it says so.
    Worker {
        /// The node the error happened at, if the worker knows it.
        node: Option<NodeId>,
    },
    /// A folder of the person belongs to another account, and one command gives it back.
    OtherAccount {
        /// The command, for a terminal.
        command: String,
    },
    /// Anything else; the code and the message say what.
    Other,
}

impl CoreFailure {
    /// A failure without a typed error.
    pub fn other(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            detail: Box::new(FailureDetail::Other),
            cause: None,
        }
    }

    /// A failure reported by the worker process.
    pub fn worker(
        code: impl Into<String>,
        message: impl Into<String>,
        node: Option<NodeId>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            detail: Box::new(FailureDetail::Worker { node }),
            cause: None,
        }
    }

    /// The same failure about a folder that belongs to another account, which `command` gives back
    /// to the person.
    #[must_use]
    pub fn of_another_account(self, command: impl Into<String>) -> Self {
        let command = command.into();
        Self {
            detail: Box::new(FailureDetail::OtherAccount { command }),
            ..self
        }
    }

    /// The values the explanation of the code asks for, by name, as far as they do not come from the
    /// typed error of another crate.
    pub fn values(&self) -> Vec<(String, String)> {
        match &*self.detail {
            FailureDetail::OtherAccount { command } => {
                vec![("command".to_owned(), command.clone())]
            }
            _ => Vec::new(),
        }
    }

    /// The same failure with `cause`, the code of what lies behind it.
    #[must_use]
    pub fn with_cause(self, cause: Option<String>) -> Self {
        Self { cause, ..self }
    }

    /// The failure of a save that would have replaced the graph file `path`, which someone
    /// else changed or made since the graph was read, as the core words it.
    pub fn graph_changed(path: &str) -> Self {
        Self::other(
            GRAPH_CHANGED,
            format!("the graph file \"{path}\" was changed since it was read"),
        )
    }

    /// Whether this failure says that someone else changed or made the graph file since the
    /// graph was read, so that the save replaced nothing.
    pub fn is_graph_changed(&self) -> bool {
        self.code == GRAPH_CHANGED
    }

    /// The failure of a save that would have replaced the recipe file `path`, which someone
    /// else changed or made since the recipe was read, as the core words it.
    pub fn recipe_changed(path: &str) -> Self {
        Self::other(
            RECIPE_CHANGED,
            format!("the recipe file \"{path}\" was changed since it was read"),
        )
    }

    /// Whether this failure says that someone else changed or made the recipe file since the
    /// recipe was read, so that the save replaced nothing.
    pub fn is_recipe_changed(&self) -> bool {
        self.code == RECIPE_CHANGED
    }

    /// Whether this failure stands for a cancel on request.
    pub fn is_cancelled(&self) -> bool {
        self.code == WbError::Cancelled.code()
    }
}

impl fmt::Display for CoreFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CoreFailure {}

/// Implements `From<$error> for CoreFailure` with the detail `$variant`.
macro_rules! typed_failure {
    ($($error:ty => $variant:ident),+ $(,)?) => {
        $(
            impl From<$error> for CoreFailure {
                fn from(error: $error) -> Self {
                    Self {
                        code: error.code().to_owned(),
                        message: error.to_string(),
                        detail: Box::new(FailureDetail::$variant(error)),
                        cause: None,
                    }
                }
            }
        )+
    };
}

typed_failure! {
    PlanError => Plan,
    GraphError => Graph,
    UseError => Use,
    EngineError => Engine,
    FormatError => Format,
    EventError => Event,
}

impl From<WbError> for CoreFailure {
    fn from(error: WbError) -> Self {
        let failure = Self::other(error.code(), error.to_string());
        match error {
            WbError::SettingsOfAnotherAccount { command } => failure.of_another_account(command),
            _ => failure,
        }
    }
}
