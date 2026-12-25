//! Turns a failure into a message in three parts: what happened, why, what to do.
//!
//! The texts are kept as [`Msg`] (a key and values) and are drawn in the language of the
//! user. For errors of `easylabs-ir`, `easylabs-api` and `easylabs-caps` the three parts are
//! the explanation of the error code in `easylabs-i18n`; the values of the error (node,
//! input, limit) are put into it. The English message of the core goes under "technical
//! details", together with the code and the place, ready to copy.

mod core_errors;
mod fields;
mod interface;
mod run_errors;

use crate::{Arg, CoreFailure, FailureDetail, Msg, RunId, place::place_of};
use easylabs_graph_model::PortAddr;
use easylabs_ir::{BlockId, NodeId};
use fields::Typed;
use std::path::PathBuf;

pub use interface::present_edit_error;

/// A page of the settings, as far as an error points at one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    /// The language of the interface.
    Language,
    /// Theme, size, fonts.
    Appearance,
    /// The arrangement of the window: simple or expert.
    Arrangement,
    /// The components that are installed after the program.
    Components,
    /// Versions and licenses.
    About,
}

/// Something the user can do about a failure with one click.
///
/// The first action of a [`Presentation`] is the one to recommend.
#[derive(Debug, Clone, PartialEq)]
pub enum FixAction {
    /// Jump to a node and select it.
    FocusNode(NodeId),
    /// Jump to an input or output of a node.
    FocusPort(PortAddr),
    /// Switch the run to the processor and start it again.
    UseCpu,
    /// Multiply the learning rate by `factor` and start again.
    LowerLearningRate {
        /// What the learning rate is multiplied by, for example `0.1`.
        factor: f32,
    },
    /// Open a page of the settings.
    OpenSettings(SettingsPage),
    /// Resume a run from its last checkpoint.
    ResumeRun(RunId),
    /// Do what failed once more.
    Retry,
    /// Show a block in the library.
    ShowBlock(BlockId),
    /// Make a variant of a block that can be changed.
    CreateVariant(BlockId),
    /// Open a file.
    OpenFile(PathBuf),
}

impl FixAction {
    /// What the action does, as a text for its button.
    pub fn label(&self) -> Msg {
        match self {
            Self::FocusNode(node) => {
                Msg::new("diag.fix.focus_node").with("node", Arg::Text(node.to_string()))
            }
            Self::FocusPort(port) => Msg::new("diag.fix.focus_port")
                .with("node", Arg::Text(port.node().to_string()))
                .with("port", Arg::Text(port.name().to_owned())),
            Self::UseCpu => Msg::new("diag.fix.use_cpu"),
            Self::LowerLearningRate { factor } => Msg::new("diag.fix.lower_learning_rate")
                .with("percent", Arg::Int(percent_of(*factor))),
            Self::OpenSettings(page) => Msg::new(match page {
                SettingsPage::Language => "diag.fix.open_settings.language",
                SettingsPage::Appearance => "diag.fix.open_settings.appearance",
                SettingsPage::Arrangement => "diag.fix.open_settings.arrangement",
                SettingsPage::Components => "diag.fix.open_settings.components",
                SettingsPage::About => "diag.fix.open_settings.about",
            }),
            Self::ResumeRun(run) => {
                Msg::new("diag.fix.resume_run").with("run", Arg::Text(run.to_string()))
            }
            Self::Retry => Msg::new("action.retry"),
            Self::ShowBlock(block) => {
                Msg::new("diag.fix.show_block").with("block", Arg::Text(block.to_string()))
            }
            Self::CreateVariant(block) => {
                Msg::new("diag.fix.create_variant").with("block", Arg::Text(block.to_string()))
            }
            Self::OpenFile(path) => Msg::new("diag.fix.open_file")
                .with("file", Arg::Text(path.to_string_lossy().into_owned())),
        }
    }
}

/// A factor as a whole percentage: `0.1` is 10.
fn percent_of(factor: f32) -> i64 {
    (f64::from(factor) * 100.0).round() as i64
}

/// A failure as the user sees it: three parts, the code, the technical details and what to
/// do about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Presentation {
    /// What happened.
    pub what: Msg,
    /// Why it happened.
    pub why: Msg,
    /// What to do.
    pub fix: Msg,
    /// The stable code of the error, for example `EL-API-232`.
    pub code: String,
    /// The details for a report, in English, ready to copy: the code, the message of the
    /// core and the place.
    pub technical: String,
    /// What can be done with one click; the first is the one to recommend.
    pub actions: Vec<FixAction>,
}

impl Presentation {
    /// The same message with the action to resume `run`, for a failure of a run that has a
    /// checkpoint. The failure itself does not say which run it belongs to.
    #[must_use]
    pub fn with_run(mut self, run: &RunId) -> Self {
        self.actions.push(FixAction::ResumeRun(run.clone()));
        self
    }

    /// The same message with the action to open `file`, where the failure concerns a file
    /// whose path the caller knows and the failure does not carry.
    #[must_use]
    pub fn with_file(mut self, file: PathBuf) -> Self {
        self.actions.push(FixAction::OpenFile(file));
        self
    }
}

/// The message for a failure of the core.
///
/// Uses the typed error behind the failure where there is one. A failure without one (a
/// failure of the worker process, the answer of the gateway) is explained from its code if
/// the explanation needs no values; otherwise it gets a general message that names the code,
/// and the technical details carry the rest. A code nobody explains gets the general message
/// of `easylabs-i18n`. Nothing here panics or hides a failure.
pub fn present(failure: &CoreFailure) -> Presentation {
    let typed = match &*failure.detail {
        FailureDetail::Plan(error) => core_errors::plan(error),
        FailureDetail::Graph(error) => core_errors::graph(error),
        FailureDetail::Use(error) => core_errors::use_error(error),
        FailureDetail::Engine(error) => run_errors::engine(error),
        FailureDetail::Format(error) => run_errors::format(error),
        FailureDetail::Event(error) => run_errors::event(error),
        FailureDetail::Worker { node } => Typed::bare(&failure.code).with_node(node.as_ref()),
        FailureDetail::OtherAccount { command } => {
            Typed::new(&failure.code).text("command", command)
        }
        FailureDetail::Other => Typed::bare(&failure.code),
    };
    let typed = typed.with_actions_by_code(&failure.code);
    fields::build(typed, &failure.message, &place_of(failure))
}
