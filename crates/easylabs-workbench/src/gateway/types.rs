//! The data that crosses the gateway between the interface and the core.

use crate::{CoreFailure, RunPlace, SourcePlace};
use easylabs_api::{BlockSpec, GradientCheck, SourceFault, ValueCheck};
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{
    DatasetManifest, EffectiveProfile, Graph, Language, Limits, NodeId, PortRef, ProjectFile,
    Recipe, RunManifest, RunStatus, SafetyProfile, TensorType,
};
use std::{collections::BTreeMap, fmt, path::PathBuf};

/// A text in both languages of EasyLabs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalizedText {
    /// English.
    pub en: String,
    /// German.
    pub de: String,
}

impl LocalizedText {
    /// The text in `language`.
    pub fn get(&self, language: Language) -> &str {
        match language {
            Language::En => &self.en,
            Language::De => &self.de,
        }
    }
}

/// How much a template asks of the person who starts from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// For the first hour.
    Beginner,
    /// Needs some knowledge of models.
    Intermediate,
    /// For experts.
    Advanced,
}

/// A template a project can start from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateInfo {
    /// The name of the template, for example `tiny-mlp`.
    pub id: String,
    /// Its title.
    pub title: LocalizedText,
    /// What the model learns and from what, in one sentence.
    pub summary: LocalizedText,
    /// What it is and what one learns from it, in plain words.
    pub explanation: LocalizedText,
    /// Whether it can also train on any text of the person's own.
    pub own_text: bool,
    /// How much it asks.
    pub difficulty: Difficulty,
}

/// What the user asks for when making a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProject {
    /// The template to start from ([`TemplateInfo::id`]).
    pub template: String,
    /// The folder of the new project. It must not be a project yet.
    pub folder: PathBuf,
    /// The name of the project, for people.
    pub name: String,
    /// The safety profile of the project, as the user chose it in the window. Making the
    /// project there is the user's approval of the new folder up to this profile
    /// ([`ProjectTrust::Approved`](easylabs_ir::ProjectTrust::Approved)).
    pub profile: SafetyProfile,
    /// The language of the project's contents.
    pub language: Language,
}

impl NewProject {
    /// The profile the file of the new project asks for: at least "Standard". Only
    /// [`NewProject::profile`] is approved and holds; the file asks for more so that the
    /// approval can be raised later in the window, which never goes beyond what the file
    /// asks for.
    pub fn asks_for(&self) -> SafetyProfile {
        match self.profile {
            SafetyProfile::Learning => SafetyProfile::Standard,
            chosen => chosen,
        }
    }
}

/// An open project, as the core describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInfo {
    /// The project folder.
    pub folder: PathBuf,
    /// The content of `easylabs.toml`. Its safety profile is only what the file asks for;
    /// the profile in effect is [`ProjectInfo::profile`].
    pub file: ProjectFile,
    /// The profile in effect for the project on this machine, decided with the approval of
    /// the user, never by `file` alone; without a profile while the folder is open for
    /// reading only. This is the profile the window shows.
    pub profile: EffectiveProfile,
    /// The bounds of the project: those of the profile in effect for it on this machine
    /// ([`ProjectInfo::profile`]), or, for a folder open for reading only, those its
    /// files are read with.
    pub limits: Limits,
    /// The graph files, relative to the folder and written with `/`, sorted.
    pub graphs: Vec<String>,
    /// The recipe files, relative to the folder and written with `/`, sorted.
    pub recipes: Vec<String>,
}

/// A graph as it was read, with where its nodes stand.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphFile {
    /// The graph.
    pub graph: Graph,
    /// What identifies the content of the graph file, for [`GraphBase::Read`].
    pub fingerprint: String,
    /// The arrangement beside it.
    pub layout: LayoutFile,
}

/// The arrangement beside a graph: where its nodes stand.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutFile {
    /// There is none.
    Missing,
    /// It was read.
    Read(GraphLayout),
    /// There is one that cannot be used, and why. The graph opens all the same; the file
    /// stays as it is until the graph is saved.
    Unusable(CoreFailure),
}

/// What a graph that is saved was made from, and so which file it may replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphBase {
    /// The graph is new: its file must not be there.
    New,
    /// The graph was read from its file or saved to it, which then had this fingerprint. A
    /// file with another content was changed by someone else and is not replaced
    /// ([`CoreFailure::is_graph_changed`]).
    Read(String),
    /// Whatever is there is replaced, because the user said so.
    Any,
}

/// A graph that was saved.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphSaved {
    /// What identifies the content of the graph file now, for the next save.
    pub fingerprint: String,
    /// Why the arrangement was not saved, if it was not. The graph is saved all the same.
    pub layout_failure: Option<CoreFailure>,
    /// Where an arrangement that could not be used is kept now, relative to the project.
    pub set_aside: Option<String>,
}

/// The texts of a block in both languages. The gateway fills them for every built-in block. A
/// block of the project comes without them and shows the texts of its file, which has one
/// language.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BlockTexts {
    /// The title.
    pub title: LocalizedText,
    /// One line about what the block does.
    pub summary: LocalizedText,
    /// One line per parameter, by name.
    pub params: BTreeMap<String, LocalizedText>,
    /// One line per input, by name.
    pub inputs: BTreeMap<String, LocalizedText>,
}

/// Whether a block passed its acceptance check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Acceptance {
    /// It passed; the gradient part may have been skipped, which `gradient` says.
    Passed {
        /// The result of the gradient part.
        gradient: GradientCheck,
        /// What its values were held to; none if the core does not say, as for a block that
        /// is built in.
        values: Option<ValueCheck>,
    },
    /// Its values passed, but nothing could derive it, so a wrong gradient would spoil a
    /// training in silence. No run uses it.
    GradientUnchecked,
    /// It failed. A block of the project may be mended; see `place`.
    Failed {
        /// The code of the failure.
        code: String,
        /// The message of the core, in English.
        message: String,
        /// Where the fault is, if the core knows it.
        place: Option<SourcePlace>,
        /// What is wrong in the source, as data, if the core knows more than the code of the
        /// failure says. The window explains it in the language of the person.
        fault: Option<SourceFault>,
    },
    /// It was not checked (yet): a draft. Nothing of a project runs before the user allows
    /// it, so every block of its own is a draft until then.
    NotChecked,
}

/// A block of the project: built in, a formula, a script, or a variant of one of them.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockInfo {
    /// The description of the block.
    pub spec: BlockSpec,
    /// Its texts in both languages: there for a built-in block, not for one of the project.
    pub texts: Option<BlockTexts>,
    /// Whether it passed its acceptance check. Only blocks that passed appear in the library.
    pub acceptance: Acceptance,
    /// The file of its source inside the project, for a block that has one.
    pub file: Option<PathBuf>,
    /// Whether it is a loss that does not take the right answers every dataset gives, the
    /// numbers of tokens: no run can train with it. `false` also where only a run can tell.
    pub refuses_tokens: bool,
}

impl BlockInfo {
    /// Whether the project describes this block itself, in a file of its own; the others come
    /// with the program.
    pub fn is_own(&self) -> bool {
        self.file.is_some()
    }
}

/// The answer to a check of a graph.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GraphCheck {
    /// The type of every output the check could work out.
    pub port_types: BTreeMap<PortRef, TensorType>,
    /// The number of trainable parameters of every node the check could work out. What two
    /// nodes share counts at one of them, so together they are those of the model.
    pub node_parameters: BTreeMap<NodeId, u64>,
    /// Every problem found; empty if the graph can run.
    pub problems: Vec<CoreFailure>,
    /// The number of trainable parameters of the model, if it can run.
    pub parameter_count: Option<u64>,
}

/// Whether the file of a split still is what its description says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitIntegrity {
    /// Size and checksum agree.
    Verified,
    /// The file changed: its size (`123 bytes`), which is compared first, or its checksum
    /// (`sha256 …`). Each value says which it is.
    Changed {
        /// What the description holds.
        expected: String,
        /// What the file has now.
        found: String,
    },
    /// The file is gone.
    Missing,
    /// Not checked yet.
    NotChecked,
}

/// A dataset of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetInfo {
    /// The path of its description inside the project, written with `/`.
    pub file: String,
    /// The description.
    pub manifest: DatasetManifest,
    /// The state of each split, by name, in the order of the description.
    pub splits: Vec<(String, SplitIntegrity)>,
}

/// The first entries of a split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetPreview {
    /// The name of the dataset.
    pub dataset: String,
    /// The name of the split.
    pub split: String,
    /// The entries, as text.
    pub items: Vec<String>,
    /// The number of entries in the split, if known.
    pub total: Option<u64>,
}

/// The name of a run, which is also the name of its folder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RunId(String);

impl RunId {
    /// The run called `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RunId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A job of the core: a run being trained, or an answer being made. Unique for the life of
/// the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(pub u64);

impl fmt::Display for JobId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "job {}", self.0)
    }
}

/// The state of a run, as the core reads it from the folder of the run. Every state the
/// core knows has its own value here, so that the window never shows a state as a
/// friendlier one: a damaged run is never finished, an interrupted run is not running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RunState {
    /// A job of this or another program works on the run now.
    Running,
    /// No job works on the run and its log ends without a final event: its worker or
    /// program stopped without a word. It can be continued from its last checkpoint.
    Interrupted,
    /// The run reached the steps its recipe plans; its log and the checkpoint of its last
    /// step prove it.
    Finished,
    /// The run stopped with an error; it can be continued from its last checkpoint.
    Failed,
    /// The run was stopped on request; it can be continued from its last checkpoint.
    Cancelled,
    /// The files of the run cannot be read or contradict each other. Nothing of it counts
    /// as a result, and it is not continued; [`RunSummary::problem`] says why.
    Damaged,
}

impl RunState {
    /// Every state, in the order of the run table.
    pub const ALL: [RunState; 6] = [
        Self::Running,
        Self::Interrupted,
        Self::Finished,
        Self::Failed,
        Self::Cancelled,
        Self::Damaged,
    ];

    /// Whether a run in this state can be continued: interrupted, failed or cancelled.
    pub fn can_resume(self) -> bool {
        matches!(self, Self::Interrupted | Self::Failed | Self::Cancelled)
    }

    /// Whether a run in this state has a result: only a finished run.
    pub fn has_result(self) -> bool {
        self == Self::Finished
    }

    /// The key of its name in the texts of the window, `run_state.<state>`.
    pub fn text_key(self) -> &'static str {
        match self {
            Self::Running => "run_state.running",
            Self::Interrupted => "run_state.interrupted",
            Self::Finished => "run_state.finished",
            Self::Failed => "run_state.failed",
            Self::Cancelled => "run_state.cancelled",
            Self::Damaged => "run_state.damaged",
        }
    }
}

/// What a run was made from besides its recipe that the project no longer has as it was
/// ([`Core::changed_since_run`](super::Core::changed_since_run)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangedInput {
    /// The graph.
    Graph,
    /// The data.
    Data,
    /// A block of the project.
    Block,
    /// The weights it started from.
    Start,
}

/// One line of the run table.
#[derive(Debug, Clone, PartialEq)]
pub struct RunSummary {
    /// The run.
    pub run: RunId,
    /// Its state.
    pub state: RunState,
    /// When it was created, as its manifest records it; none if the manifest cannot be
    /// read.
    pub created_utc: Option<String>,
    /// The graph it trains, relative to the project; none if its recipe cannot be read.
    pub graph: Option<String>,
    /// The seed it trains with; none if its recipe cannot be read.
    pub seed: Option<u64>,
    /// The step of its last event.
    pub last_step: Option<u64>,
    /// The loss of its last step.
    pub last_loss: Option<f64>,
    /// Whether it has a checkpoint, so that it can be resumed or tried out.
    pub has_checkpoint: bool,
    /// Why the run is damaged, if it is ([`RunState::Damaged`]).
    pub problem: Option<CoreFailure>,
    /// Whether it can be continued now: its state allows it ([`RunState::can_resume`]) and
    /// its files pass the limits of the profile in force, as the core decides. A run that
    /// passed the limits it was started under need not pass stricter ones. A run that may
    /// still compute on another machine, or whose files may lie there, is not continued before
    /// it was connected to or given up there.
    pub resumable: bool,
    /// The other machine that computed its last segment or may still compute it; none for
    /// this computer.
    pub place: Option<RunPlace>,
}

impl RunSummary {
    /// The runs of `runs` (oldest first, as the core lists them) that "Resume" may continue,
    /// newest first: those the core can continue now ([`RunSummary::resumable`]). A run whose
    /// state would let it go on, but which the core does not continue now (for instance
    /// under a stricter profile), is passed over. Whether "Resume" is offered and which run
    /// it continues are both decided here.
    pub fn resumable_newest_first(runs: &[RunSummary]) -> impl Iterator<Item = &RunSummary> {
        runs.iter().rev().filter(|run| run.resumable)
    }
}

/// What a job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// It trains a run.
    Run,
    /// It lets the model of a run answer an input. The run does not change, and nothing is
    /// lost when the job is stopped.
    TryOut,
}

/// A job that runs now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveJob {
    /// The job.
    pub job: JobId,
    /// The run it works on.
    pub run: RunId,
    /// What it does with the run.
    pub kind: JobKind,
    /// The machine that computes the run; none for this computer. A run on another machine
    /// goes on when its job is let go of
    /// ([`Core::leave_job`](crate::Core::leave_job)).
    pub machine: Option<String>,
}

/// A temporary file of the program that a write of the core could not remove, because another
/// program (a virus scanner, a backup) holds it. What was written is complete; the file is
/// never the only copy of anything and can be deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftBehind {
    /// The file, by its path inside the project or its name, as a message shows it.
    pub file: String,
    /// Why it could not be removed.
    pub reason: String,
}

/// Everything the core knows about a run, in a size that does not grow with the run.
#[derive(Debug, Clone, PartialEq)]
pub struct RunDetail {
    /// The run.
    pub run: RunId,
    /// What it was made with.
    pub manifest: RunManifest,
    /// Its recipe.
    pub recipe: Recipe,
    /// What its event log says.
    pub log: RunLog,
}

/// What the event log of a run says, without its events. A log grows with its run, up to
/// the limit of its profile; nothing on the way from a run to the window holds it whole.
/// The events of a run reach the window through the feed of its job, in bounded batches.
#[derive(Debug, Clone, PartialEq)]
pub struct RunLog {
    /// How the log says the run stands.
    pub status: RunStatus,
    /// The segments the run was computed in: the starts of the log.
    pub segments: u64,
    /// The number of complete lines, one event each.
    pub events: u64,
    /// The step of the last event.
    pub last_step: Option<u64>,
    /// The loss of the last step.
    pub last_loss: Option<f64>,
    /// The step of the last checkpoint.
    pub checkpoint_step: Option<u64>,
    /// Whether the log ends in the rest of a line that was being written.
    pub torn_tail: bool,
}

/// A new variant of a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantInfo {
    /// The id of the variant.
    pub block: easylabs_ir::BlockId,
    /// The block it was made from.
    pub origin: easylabs_ir::BlockId,
    /// The file of its source inside the project.
    pub file: PathBuf,
}
