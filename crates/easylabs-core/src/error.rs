//! The errors of the core and the failure a job or a worker reports.

use crate::text::{MAX_CODE_BYTES, clean_text};
use crate::{
    agent::AgentError, elsewhere::AwayError, evaluate::EvaluationError,
    old_project::OldProjectError, run_removal::RunRemovalError, seed_group::SeedGroupError,
    start::StartError, training_kind::TrainingKindError, try_out::TryOutError,
};
use easylabs_blocks::BlocksError;
use easylabs_caps::CapError;
use easylabs_data::DataError;
use easylabs_graph_model::LayoutError;
use easylabs_ir::{
    EventError, FormatError, GraphError, ImportError, LeftOver, NodeId, PathError, ReadError,
    TrustError, VerifyError, WriteError,
};
use easylabs_std::StdError;
use easylabs_weights::ExportError;
use serde::{Deserialize, Serialize};
use std::fmt;

/// A failure as a user sees it: a stable code, a message and, where they are known, the node
/// of the graph it concerns and the code of what lies behind it.
///
/// Jobs end with one ([`JobEnd::Failed`](crate::JobEnd::Failed)), and the worker sends one
/// when it cannot do what it was asked. A failure from the worker is untrusted text; the
/// core cleans it before it passes it on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    /// The stable code, for example `EL-API-232`.
    pub code: String,
    /// The message, one or more English sentences.
    pub message: String,
    /// The node of the graph the failure concerns, if it is known.
    pub node: Option<NodeId>,
    /// The code of what lies behind the failure, if that has one of its own: for a run that
    /// goes on on another machine, why there is no connection to it. The message names it as
    /// well; alone, whoever shows the failure can explain it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
}

impl Failure {
    /// A failure without a node and without a cause.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            node: None,
            cause: None,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl From<&CoreError> for Failure {
    fn from(error: &CoreError) -> Self {
        match error {
            CoreError::Worker(failure) => failure.clone(),
            other => Self {
                node: other.node().cloned(),
                ..Self::new(other.code(), other.to_string())
            },
        }
    }
}

/// Why the core refused or failed a request. Each kind has a stable code; errors of other
/// crates keep theirs.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CoreError {
    /// The operating system refused a step on a file or folder.
    #[error("{operation} \"{path}\" failed: {detail}")]
    Io {
        /// The step, for example `creating the folder`.
        operation: &'static str,
        /// The file or folder.
        path: String,
        /// What the operating system reported.
        detail: String,
    },
    /// The folder holds no `easylabs.toml`.
    #[error("\"{folder}\" is not an EasyLabs project: it has no easylabs.toml")]
    NotAProject {
        /// The folder.
        folder: String,
    },
    /// A new project was to be made in a folder that is not empty.
    #[error("the folder \"{folder}\" is not empty; a new project needs an empty or new folder")]
    FolderNotEmpty {
        /// The folder.
        folder: String,
    },
    /// No template has this name.
    #[error("there is no template \"{template}\"; the templates are: {known}")]
    UnknownTemplate {
        /// The name that was asked for.
        template: String,
        /// The names of the templates there are.
        known: String,
    },
    /// Another job works on the run.
    #[error("the run \"{run}\" is in use by another job; wait until it ends")]
    RunBusy {
        /// The run.
        run: String,
    },
    /// The project has no run of this name.
    #[error("the project has no run \"{run}\"")]
    UnknownRun {
        /// The name that was asked for.
        run: String,
    },
    /// A finished run cannot be continued.
    #[error("the run \"{run}\" is finished; a finished run is not continued")]
    RunFinished {
        /// The run.
        run: String,
    },
    /// A new file could not be written under its name; an existing file is never replaced.
    #[error(
        "\"{path}\" could not be written as a new file: {detail}. EasyLabs never replaces an \
         existing file with a new one"
    )]
    Publish {
        /// The file.
        path: String,
        /// What the operating system reported.
        detail: String,
        /// The temporary file of the write that could not be removed, which `detail`
        /// names too. Usually `None`.
        left_over: Option<Box<LeftOver>>,
    },
    /// The worker program could not be started.
    #[error("the worker \"{program}\" could not be started: {detail}")]
    WorkerStart {
        /// The program.
        program: String,
        /// What the operating system reported.
        detail: String,
    },
    /// The cap could not be put on the worker; it was ended.
    #[error("the worker could not be capped and was ended: {source} ({})", source.code())]
    Cap {
        /// What the cap reported.
        source: CapError,
    },
    /// The worker said something that is not part of the protocol.
    #[error("the worker broke the protocol and was ended: {detail}")]
    WorkerProtocol {
        /// What it said, shortened, or what was wrong with it.
        detail: String,
    },
    /// The worker did not write in time what it had to write; it was ended with every
    /// process it started.
    #[error("the worker {detail} and was ended with every process it started")]
    WorkerTimeout {
        /// What it did not do in which time, for example `did not greet within 30 s`.
        detail: String,
    },
    /// The worker ended before it finished.
    #[error("the worker stopped before it was done ({status}){tail}")]
    WorkerExited {
        /// How it ended, for example `exit code 3`.
        status: String,
        /// The end of what it wrote to its error output, introduced by a colon, or nothing.
        tail: String,
    },
    /// The worker and what it started held more memory together than they may, and the cap
    /// ended them. Only where the system refuses a program no memory (macOS); elsewhere the
    /// worker itself says that it got none.
    #[error(
        "the worker held {held_mib} MiB of memory, more than the {allowed_mib} MiB it may have, \
         and was ended with every process it started"
    )]
    WorkerOverMemory {
        /// What it held with every process it started, in MiB.
        held_mib: u64,
        /// What it may hold, in MiB.
        allowed_mib: u32,
    },
    /// An event of the worker breaks the rules of the event log.
    #[error("the worker reported an event that breaks the rules of a run and was ended: {detail}")]
    WorkerEvent {
        /// The rule that is broken.
        detail: String,
    },
    /// A checkpoint the worker reported is not the file the core expects.
    #[error("the worker reported a checkpoint the core does not accept and was ended: {detail}")]
    CheckpointRefused {
        /// What is wrong.
        detail: String,
    },
    /// A run is to be continued with another engine than it was made with.
    #[error(
        "the run was made with the engine {recorded} and cannot be continued with {found}; \
         start a new run instead"
    )]
    EngineChanged {
        /// The engine the manifest records.
        recorded: String,
        /// The engine of the worker.
        found: String,
    },
    /// A file in the folder of a run does not match the manifest of the run.
    #[error("the run \"{run}\" does not match its manifest: {detail}")]
    RunMismatch {
        /// The run.
        run: String,
        /// What does not match.
        detail: String,
    },
    /// The settings of the user could not be read or written.
    #[error("the settings file \"{path}\" is not usable: {detail}")]
    Settings {
        /// The file.
        path: String,
        /// What is wrong.
        detail: String,
    },
    /// The folder of the settings belongs to another account, since EasyLabs was started with `sudo`
    /// once: what the person decided cannot be read, or cannot be written down.
    #[error("the folder of the settings belongs to another account; this gives it back: {command}")]
    SettingsOfAnotherAccount {
        /// The command that gives it back to the person, for a terminal.
        command: String,
    },
    /// An order for the worker would be larger than a line of the protocol may be.
    #[error("the order for the worker has {bytes} bytes, more than the {limit} bytes of a line")]
    RequestTooLarge {
        /// The size of the order.
        bytes: usize,
        /// The largest line.
        limit: usize,
    },
    /// No job has this number.
    #[error("there is no job {job}")]
    UnknownJob {
        /// The number that was asked for.
        job: u64,
    },
    /// A block file of the project is not usable.
    #[error("the block file \"{file}\" is not usable: {reason}")]
    BlockFile {
        /// The file inside the project.
        file: String,
        /// What is wrong.
        reason: String,
        /// The first node of the graph that uses the block, if a graph was looked at that
        /// does.
        node: Option<NodeId>,
    },
    /// A block of the project cannot be used, read or changed. The code is the one of the
    /// reason; its texts name files by their path inside the project.
    #[error("{error}")]
    Blocks {
        /// The reason. Boxed, so that every `Result` with an error stays small.
        error: Box<BlocksError>,
        /// The first node of the graph that uses the block, if a graph was looked at that
        /// does.
        node: Option<NodeId>,
    },
    /// The log of a run says it finished, but the checkpoint of its last step is not the
    /// file the log records: the finish is not proven, and the run counts as damaged.
    #[error(
        "the log of the run \"{run}\" says it finished, but the checkpoint of its last step \
         is not the file the log records, so the finish is not proven: {detail}"
    )]
    FinishUnproven {
        /// The run.
        run: String,
        /// What is wrong with the checkpoint.
        detail: String,
    },
    /// A run is to be continued on another device than the one its last checkpoint was
    /// computed on, without the consent of the user.
    #[error(
        "the run continues from a checkpoint computed on \"{recorded}\", but the worker \
         computes on \"{found}\"; on another device the numbers of the run may differ from \
         those of a run in one piece, so it continues there only with the consent to another \
         device"
    )]
    DeviceChanged {
        /// The device the last checkpoint was computed on.
        recorded: String,
        /// The device of the worker.
        found: String,
    },
    /// The file of a graph is not the one the graph was read from any more, or a new graph
    /// was to get a name that is taken.
    #[error(
        "the graph file \"{file}\" was changed or made by another program since the graph was \
         opened, so it was not replaced"
    )]
    GraphChanged {
        /// The file inside the project.
        file: String,
    },
    /// The file of a recipe is not the one the recipe was read from any more, or a new
    /// recipe was to get a name that is taken.
    #[error(
        "the recipe file \"{file}\" was changed or made by another program since the recipe \
         was opened, so it was not replaced"
    )]
    RecipeChanged {
        /// The file inside the project.
        file: String,
    },
    /// A dataset is not removed while a run computes with it.
    #[error(
        "the run \"{run}\" computes with the dataset \"{dataset}\" now, so nothing of it was \
         removed"
    )]
    DatasetInUse {
        /// The name of the dataset.
        dataset: String,
        /// The run, or the group of runs.
        run: String,
    },
    /// A value of a request is not usable.
    #[error("{what} is not usable: {reason}")]
    Invalid {
        /// The value.
        what: String,
        /// What is wrong.
        reason: String,
    },
    /// The worker could not do what it was asked. The code is the worker's.
    #[error("{0}")]
    Worker(Failure),
    /// A file of the project does not have its format. The code is the format's.
    #[error(transparent)]
    Format(#[from] FormatError),
    /// A graph file is broken. The code is the graph's.
    #[error(transparent)]
    Graph(#[from] GraphError),
    /// The arrangement beside a graph cannot be used or written. The code is the arrangement's.
    #[error(transparent)]
    Layout(#[from] LayoutError),
    /// A path inside the project was refused. The code is the path's.
    #[error(transparent)]
    Path(#[from] PathError),
    /// The event log of a run is damaged. The code is the log's.
    #[error("the event log of the run is damaged: {0}")]
    Log(#[from] EventError),
    /// The profile in effect does not allow the run. The code is the trust rule's.
    #[error(transparent)]
    Trust(#[from] TrustError),
    /// A file is not the file that was recorded. The code is the check's.
    #[error(transparent)]
    Verify(#[from] VerifyError),
    /// A file could not be read. The code is the reader's.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// A file could not be written. The code is the writer's.
    #[error(transparent)]
    Write(#[from] WriteError),
    /// A graph of the earlier application could not be imported. The code is the
    /// importer's.
    #[error(transparent)]
    Import(#[from] ImportError),
    /// The model of a run could not be exported. The code is the export's.
    #[error(transparent)]
    Export(#[from] ExportError),
    /// A group of runs that differ only in their seed was refused. The code is the group's.
    #[error(transparent)]
    SeedGroup(#[from] SeedGroupError),
    /// An evaluation of a run was refused. The code is the evaluation's.
    #[error(transparent)]
    Evaluation(#[from] EvaluationError),
    /// A model cannot be tried out as asked. The code is the one of the refusal.
    #[error(transparent)]
    TryOut(#[from] TryOutError),
    /// Something that comes with EasyLabs cannot be used. The code is the one of its crate.
    #[error(transparent)]
    BuiltIn(#[from] StdError),
    /// A run cannot start from the weights it was given, or a model was not taken into the
    /// project. The code is that of the reason.
    #[error(transparent)]
    Start(#[from] StartError),
    /// The recipe asks for a kind of training this version does not compute, or for more of it
    /// than the safety profile allows. The code is that of the reason.
    #[error(transparent)]
    TrainingKind(#[from] TrainingKindError),
    /// An agent cannot work with the project, or a proposal of one was not carried out. The
    /// code is that of the reason.
    #[error(transparent)]
    Agent(#[from] AgentError),
    /// Something about a run on another machine did not work. The code is that of the reason.
    #[error(transparent)]
    Away(#[from] AwayError),
    /// A run was not removed. The code is that of the reason.
    #[error(transparent)]
    RunRemoval(#[from] RunRemovalError),
    /// A dataset was refused, for example one of pictures where text is needed. The code is
    /// the one of the dataset. Boxed, so that every `Result` with an error stays small.
    #[error(transparent)]
    Data(Box<DataError>),
    /// A project of the earlier application was not taken over. The code is that of the reason.
    #[error(transparent)]
    OldProject(#[from] OldProjectError),
    /// `error`, after which temporary files of earlier writes of the same request stay,
    /// which could not be removed. The code and the node are those of `error`.
    #[error("{error}{}", left_behind(left_over))]
    LeftBehind {
        /// What went wrong.
        error: Box<CoreError>,
        /// The temporary files that stay, each with the reason.
        left_over: Vec<LeftOver>,
    },
    /// An error whose message was too long, held control characters or named a folder of
    /// the machine, as it is passed on: its code and its message, with the folders named,
    /// cleaned and shortened. The code is the one of the error; what the error was about is
    /// kept as well.
    #[error("{message}")]
    Shortened {
        /// The code of the error.
        code: String,
        /// Its message, with the folders named, cleaned and shortened.
        message: String,
        /// The node of the graph the error concerned, if it was known
        /// ([`CoreError::node`]).
        node: Option<NodeId>,
        /// Whether the error was a problem a check of a graph reports
        /// ([`CoreError::is_graph_problem`]).
        graph_problem: bool,
        /// The temporary files that stay after the error ([`CoreError::left_over`]), each
        /// with its full path for whoever removes it later and with the name it shows and
        /// the reason named, cleaned and shortened like the message.
        left_over: Vec<LeftOver>,
    },
}

impl From<BlocksError> for CoreError {
    fn from(error: BlocksError) -> Self {
        Self::Blocks {
            error: Box::new(error),
            node: None,
        }
    }
}

impl From<DataError> for CoreError {
    fn from(error: DataError) -> Self {
        Self::Data(Box::new(error))
    }
}

/// The sentences that name the temporary files `left_over`, each after a semicolon.
fn left_behind(left_over: &[LeftOver]) -> String {
    left_over.iter().map(|left| format!("; {left}")).collect()
}

impl CoreError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &str {
        match self {
            Self::Io { .. } => "EL-CORE-001",
            Self::NotAProject { .. } => "EL-CORE-002",
            Self::FolderNotEmpty { .. } => "EL-CORE-003",
            Self::UnknownTemplate { .. } => "EL-CORE-004",
            Self::RunBusy { .. } => "EL-CORE-005",
            Self::UnknownRun { .. } => "EL-CORE-006",
            Self::RunFinished { .. } => "EL-CORE-007",
            Self::Publish { .. } => "EL-CORE-008",
            Self::WorkerStart { .. } => "EL-CORE-009",
            Self::Cap { .. } => "EL-CORE-010",
            Self::WorkerProtocol { .. } => "EL-CORE-011",
            Self::WorkerTimeout { .. } => "EL-CORE-012",
            Self::WorkerExited { .. } => "EL-CORE-013",
            Self::WorkerEvent { .. } => "EL-CORE-014",
            Self::CheckpointRefused { .. } => "EL-CORE-015",
            Self::EngineChanged { .. } => "EL-CORE-016",
            Self::RunMismatch { .. } => "EL-CORE-017",
            Self::Settings { .. } => "EL-CORE-018",
            Self::RequestTooLarge { .. } => "EL-CORE-019",
            Self::UnknownJob { .. } => "EL-CORE-020",
            Self::BlockFile { .. } => "EL-CORE-021",
            Self::Invalid { .. } => "EL-CORE-022",
            Self::FinishUnproven { .. } => "EL-CORE-025",
            Self::DeviceChanged { .. } => "EL-CORE-026",
            Self::GraphChanged { .. } => "EL-CORE-028",
            Self::RecipeChanged { .. } => "EL-CORE-029",
            Self::DatasetInUse { .. } => "EL-CORE-030",
            Self::WorkerOverMemory { .. } => "EL-CORE-032",
            Self::SettingsOfAnotherAccount { .. } => "EL-CORE-033",
            Self::Worker(failure) => &failure.code,
            Self::Blocks { error, .. } => error.code(),
            Self::Format(error) => error.code(),
            Self::Graph(error) => error.code(),
            Self::Layout(error) => error.code(),
            Self::Path(error) => error.code(),
            Self::Log(error) => error.code(),
            Self::Trust(error) => error.code(),
            Self::Verify(error) => error.code(),
            Self::Read(error) => error.code(),
            Self::Write(error) => error.code(),
            Self::Import(error) => error.code(),
            Self::Export(error) => error.code(),
            Self::SeedGroup(error) => error.code(),
            Self::Evaluation(error) => error.code(),
            Self::TryOut(error) => error.code(),
            Self::BuiltIn(error) => error.code(),
            Self::Start(error) => error.code(),
            Self::TrainingKind(error) => error.code(),
            Self::Agent(error) => error.code(),
            Self::Away(error) => error.code(),
            Self::RunRemoval(error) => error.code(),
            Self::Data(error) => error.code(),
            Self::OldProject(error) => error.code(),
            Self::LeftBehind { error, .. } => error.code(),
            Self::Shortened { code, .. } => code,
        }
    }

    /// The node of the graph the error concerns, if it is known.
    pub fn node(&self) -> Option<&NodeId> {
        match self {
            Self::Worker(failure) => failure.node.as_ref(),
            Self::Graph(error) => error.node(),
            Self::BlockFile { node, .. } | Self::Blocks { node, .. } => node.as_ref(),
            Self::LeftBehind { error, .. } => error.node(),
            Self::Shortened { node, .. } => node.as_ref(),
            _ => None,
        }
    }

    /// The temporary files that stay after this error because they could not be removed,
    /// each with the reason; the message names them too.
    /// [`easylabs_ir::remove_left_over`] removes them later. Usually empty.
    pub fn left_over(&self) -> Vec<&LeftOver> {
        match self {
            Self::LeftBehind { error, left_over } => {
                let mut all: Vec<&LeftOver> = left_over.iter().collect();
                all.extend(error.left_over());
                all
            }
            Self::Publish { left_over, .. } => left_over.as_deref().into_iter().collect(),
            Self::Write(error) | Self::Path(PathError::Write(error)) => {
                error.left_over().into_iter().collect()
            }
            Self::Blocks { error, .. } => match &**error {
                BlocksError::Write { error, .. } => error.left_over().into_iter().collect(),
                _ => Vec::new(),
            },
            Self::Data(error) => error.left_over().iter().collect(),
            Self::Agent(error) => error.left_over().into_iter().collect(),
            Self::OldProject(error) => error.left_over().iter().collect(),
            Self::Shortened { left_over, .. } => left_over.iter().collect(),
            _ => Vec::new(),
        }
    }

    /// This error with `user` as the node that uses the block, if it is about the files of a
    /// block.
    pub(crate) fn used_by(mut self, user: Option<&NodeId>) -> Self {
        if let Self::BlockFile { node, .. } | Self::Blocks { node, .. } = &mut self {
            *node = user.cloned();
        }
        self
    }

    /// This error, after which the temporary files `left_over` of earlier writes stay. The
    /// error itself if there are none.
    pub(crate) fn leaving(self, left_over: Vec<LeftOver>) -> Self {
        if left_over.is_empty() {
            return self;
        }
        Self::LeftBehind {
            error: Box::new(self),
            left_over,
        }
    }

    /// Whether the error is a problem of the graph or of the files it uses that a check
    /// reports, rather than a failure to check at all: the graph or a file of the project is
    /// refused, the worker refuses the graph, or a block file is not usable.
    pub fn is_graph_problem(&self) -> bool {
        match self {
            Self::Graph(_)
            | Self::Format(_)
            | Self::Worker(_)
            | Self::Invalid { .. }
            | Self::BlockFile { .. }
            | Self::Blocks { .. } => true,
            Self::Data(error) => matches!(**error, DataError::NotText { .. }),
            Self::Shortened { graph_problem, .. } => *graph_problem,
            Self::LeftBehind { error, .. } => error.is_graph_problem(),
            _ => false,
        }
    }

    /// The dataset whose name a stopped import or split holds, if that is why the call was
    /// refused.
    pub fn unfinished_dataset(&self) -> Option<&str> {
        match self {
            Self::Data(error) => match &**error {
                DataError::Unfinished { dataset } => Some(dataset),
                _ => None,
            },
            Self::LeftBehind { error, .. } => error.unfinished_dataset(),
            _ => None,
        }
    }

    /// What is wrong with the event log of a run, for a reader who may not see what its lines
    /// say: the number of the damaged line, if the error names one, and nothing of the line.
    /// `None` for an error about something else.
    pub(crate) fn log_damage(&self) -> Option<String> {
        let line = match self {
            Self::LeftBehind { error, .. } => return error.log_damage(),
            Self::Log(
                EventError::Line { line, .. }
                | EventError::OutOfOrder { line, .. }
                | EventError::UnsupportedSchemaVersion { line, .. }
                | EventError::Invalid { line, .. },
            ) => Some(*line),
            Self::Log(EventError::NotFinite { .. } | EventError::Read(_)) => None,
            // The codes of `EventError`: only the message is left of such an error.
            Self::Shortened { code, .. } if code.starts_with("EL-IR-23") => None,
            _ => return None,
        };
        Some(match line {
            Some(line) => format!("the event log of the run is damaged at line {line}"),
            None => "the event log of the run could not be read".to_owned(),
        })
    }

    /// The same error with every folder of `folders` in its texts named as `folders` says
    /// ([`KnownFolders::name`](crate::KnownFolders::name)).
    #[must_use]
    pub fn name_folders(mut self, folders: &crate::KnownFolders) -> Self {
        for text in self.texts_mut() {
            *text = folders.name(text);
        }
        self
    }

    /// An [`CoreError::Io`] for `path`.
    pub(crate) fn io(
        operation: &'static str,
        path: &std::path::Path,
        error: &std::io::Error,
    ) -> Self {
        Self::Io {
            operation,
            path: path.display().to_string(),
            detail: error.to_string(),
        }
    }

    /// The same error with every way of writing `folder` in its texts replaced by `shown`;
    /// with `shown` = `"."`, paths inside `folder` are written relative to it. See
    /// [`name_folder`](crate::name_folder).
    #[must_use]
    pub fn name_folder(mut self, folder: &std::path::Path, shown: &str) -> Self {
        for text in self.texts_mut() {
            *text = crate::shown_paths::name_folder(text, folder, shown);
        }
        self
    }

    /// The same error, measured as it is formatted, as the core passes it on: its message
    /// has at most `max_bytes` bytes and no control character other than a line break or a
    /// tab, its code at most [`MAX_CODE_BYTES`] bytes and no control character at all.
    ///
    /// Before anything else, every folder of `folders` in its texts is named as `folders`
    /// says, in the whole texts as they are, so that neither a character that cleaning
    /// changes nor a cut keeps a folder from being found. An error that then keeps the
    /// bounds and names no folder is returned as it is. Otherwise each of its own texts is
    /// cleaned and shortened to an equal share of the room the fixed words leave; each text
    /// appears once in a message, so the message shrinks by what its texts lose. An error
    /// that still does not keep it (one of another crate, whose texts the core does not
    /// reach, or one with a code too long) becomes [`CoreError::Shortened`]: its code and
    /// its whole message, with the folders named, cleaned and shortened, its node, whether
    /// it is a problem of a graph, and the temporary files that stay after it
    /// ([`CoreError::left_over`]), so that a cut never loses one.
    #[must_use]
    pub(crate) fn bounded(self, max_bytes: usize, folders: &crate::KnownFolders) -> Self {
        let mut error = self.name_folders(folders);
        if error.fits(max_bytes, folders) {
            return error;
        }
        let message = error.to_string();
        let mut texts = error.texts_mut();
        let own: usize = texts.iter().map(|text| text.len()).sum();
        let fixed = message.len().saturating_sub(own);
        let share = max_bytes.saturating_sub(fixed) / texts.len().max(1);
        for text in &mut texts {
            **text = clean_text(text, true, share);
        }
        if error.fits(max_bytes, folders) {
            return error;
        }
        let left_over = error
            .left_over()
            .into_iter()
            .map(|left| LeftOver {
                shown: clean_text(&folders.name(&left.shown), true, max_bytes),
                reason: clean_text(&folders.name(&left.reason), true, max_bytes),
                ..left.clone()
            })
            .collect();
        Self::Shortened {
            code: clean_text(&folders.name(error.code()), false, MAX_CODE_BYTES),
            message: clean_text(&folders.name(&error.to_string()), true, max_bytes),
            node: error.node().cloned(),
            graph_problem: error.is_graph_problem(),
            left_over,
        }
    }

    /// Whether the error, as it is formatted, may be passed on as it is ([`Self::bounded`]):
    /// it keeps the bounds and names none of `folders`.
    fn fits(&self, max_bytes: usize, folders: &crate::KnownFolders) -> bool {
        let code = self.code();
        let message = self.to_string();
        code.len() <= MAX_CODE_BYTES
            && clean_text(code, false, MAX_CODE_BYTES) == code
            && message.len() <= max_bytes
            && clean_text(&message, true, max_bytes) == message
            && !folders.reveals(code)
            && !folders.reveals(&message)
    }

    /// Every text of the error that may hold a path. The errors of the files of a project
    /// (format, graph, arrangement, trust, reading and importing) hold what a file says
    /// and the rule it breaks, never a path of the machine, and are left as they are; so is an
    /// error of what comes with EasyLabs, which names built-in files only, and one of a
    /// dataset, which names a folder outside the project by its last part. The name an
    /// error of `easylabs-ir` shows (`shown`) is usually the last part of the path, but it
    /// is set by whoever made the error, so it counts as a text that may hold a path.
    fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::Io { path, detail, .. } | Self::Settings { path, detail } => vec![path, detail],
            Self::Publish {
                path,
                detail,
                left_over,
            } => {
                let mut texts = vec![path, detail];
                texts.extend(
                    left_over
                        .as_deref_mut()
                        .into_iter()
                        .flat_map(left_over_texts),
                );
                texts
            }
            Self::NotAProject { folder } | Self::FolderNotEmpty { folder } => vec![folder],
            Self::UnknownTemplate { template, known } => vec![template, known],
            Self::RunBusy { run } | Self::UnknownRun { run } | Self::RunFinished { run } => {
                vec![run]
            }
            Self::WorkerStart { program, detail } => vec![program, detail],
            Self::WorkerProtocol { detail }
            | Self::WorkerTimeout { detail }
            | Self::WorkerEvent { detail }
            | Self::CheckpointRefused { detail } => vec![detail],
            Self::WorkerExited { status, tail } => vec![status, tail],
            Self::EngineChanged { recorded, found } | Self::DeviceChanged { recorded, found } => {
                vec![recorded, found]
            }
            Self::RunMismatch { run, detail } | Self::FinishUnproven { run, detail } => {
                vec![run, detail]
            }
            Self::BlockFile { file, reason, .. } => vec![file, reason],
            Self::GraphChanged { file } | Self::RecipeChanged { file } => vec![file],
            Self::DatasetInUse { dataset, run } => vec![dataset, run],
            Self::SettingsOfAnotherAccount { command } => vec![command],
            Self::Invalid { what, reason } => vec![what, reason],
            Self::Worker(failure) => vec![&mut failure.message],
            Self::LeftBehind { error, left_over } => {
                let mut texts = error.texts_mut();
                texts.extend(left_over.iter_mut().flat_map(left_over_texts));
                texts
            }
            Self::Export(error) => error.texts_mut(),
            Self::SeedGroup(error) => error.texts_mut(),
            Self::Evaluation(error) => error.texts_mut(),
            Self::TryOut(error) => error.texts_mut(),
            Self::Shortened {
                message, left_over, ..
            } => {
                let mut texts = vec![message];
                texts.extend(left_over.iter_mut().flat_map(left_over_texts));
                texts
            }
            Self::Start(error) => error.texts_mut(),
            Self::Away(error) => error.texts_mut(),
            Self::RunRemoval(error) => error.texts_mut(),
            Self::Path(error) | Self::Verify(VerifyError::Path(error)) => path_texts(error),
            // The errors of reading and writing a file name it by `shown` in their message;
            // `path` stays the whole path for a caller that acts on the file, as the full
            // path of a temporary file that stays does for whoever removes it.
            Self::Verify(VerifyError::Io { shown, detail, .. }) => vec![shown, detail],
            Self::Write(WriteError::Io {
                shown,
                detail,
                left_over,
                ..
            }) => {
                let mut texts = vec![shown, detail];
                texts.extend(
                    left_over
                        .as_deref_mut()
                        .into_iter()
                        .flat_map(left_over_texts),
                );
                texts
            }
            Self::Write(WriteError::Exists {
                shown, left_over, ..
            }) => {
                let mut texts = vec![shown];
                texts.extend(
                    left_over
                        .as_deref_mut()
                        .into_iter()
                        .flat_map(left_over_texts),
                );
                texts
            }
            Self::Verify(
                VerifyError::TooLarge { shown, .. }
                | VerifyError::SizeMismatch { shown, .. }
                | VerifyError::ChecksumMismatch { shown, .. },
            )
            | Self::Write(WriteError::NoFileName { shown, .. }) => vec![shown],
            Self::Cap { .. }
            | Self::WorkerOverMemory { .. }
            | Self::RequestTooLarge { .. }
            | Self::UnknownJob { .. }
            | Self::Verify(VerifyError::Expected { .. })
            | Self::Format(_)
            | Self::Graph(_)
            | Self::Layout(_)
            | Self::Trust(_)
            | Self::Read(_)
            | Self::Import(_)
            | Self::BuiltIn(_)
            | Self::Blocks { .. }
            | Self::Data(_) => Vec::new(),
            Self::TrainingKind(error) => error.texts_mut(),
            Self::Agent(error) => error.texts_mut(),
            Self::OldProject(error) => error.texts_mut(),
            Self::Log(error) => log_texts(error),
        }
    }
}

/// The texts of an error about an event log that quote what a line of the log says. They are
/// cleaned and cut one by one, so that the error stays what it is and keeps its line.
fn log_texts(error: &mut EventError) -> Vec<&mut String> {
    match error {
        EventError::Line { detail, .. } => vec![detail],
        EventError::Invalid { reason, .. } => vec![reason],
        EventError::Read(ReadError::Syntax { detail } | ReadError::File { detail }) => {
            vec![detail]
        }
        EventError::Read(ReadError::DuplicateKey { key }) => vec![key],
        EventError::OutOfOrder { .. }
        | EventError::NotFinite { .. }
        | EventError::UnsupportedSchemaVersion { .. }
        | EventError::Read(ReadError::TooLarge { .. }) => Vec::new(),
    }
}

/// The texts of a temporary file that stayed that a message shows and that may hold a path
/// of the machine: the name it shows (set by whoever made it) and the reason the operating
/// system gave. Its full path stays as it is, for whoever removes it later; no message
/// shows it.
fn left_over_texts(left: &mut LeftOver) -> Vec<&mut String> {
    vec![&mut left.shown, &mut left.reason]
}

/// The texts of a refused path that may hold a path of the machine: the name of the project
/// folder and the detail of [`PathError::Root`]. The other kinds name the path from the
/// project folder on.
fn path_texts(error: &mut PathError) -> Vec<&mut String> {
    match error {
        PathError::Root { shown, detail, .. } => vec![shown, detail],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::{BlockId, WriteStage};
    use easylabs_legacy_import::LegacyError;
    use std::path::Path;

    /// A project folder on a machine; the name of the user must not reach a message.
    const ROOT: &str = r"C:\Users\someone\lab";
    /// The name of the user in [`ROOT`].
    const USER: &str = "someone";

    /// One error of each kind. Every text that may hold a path names one inside [`ROOT`],
    /// written in one of the ways a machine writes it.
    fn every_kind() -> Vec<CoreError> {
        let verbatim = r"\\?\C:\Users\someone\lab\runs\r1\events.jsonl".to_owned();
        let plain = r"C:\Users\someone\lab\runs\r1".to_owned();
        let forward = "C:/Users/someone/lab/data/tiny/train.txt".to_owned();
        let root = ROOT.to_owned();
        let said = |path: &str| format!("the file \"{path}\" was not found");
        vec![
            CoreError::Io {
                operation: "reading the folder",
                path: verbatim.clone(),
                detail: said(&plain),
            },
            CoreError::NotAProject {
                folder: root.clone(),
            },
            CoreError::FolderNotEmpty {
                folder: verbatim.clone(),
            },
            CoreError::UnknownTemplate {
                template: "mlp".to_owned(),
                known: "tiny-bytes".to_owned(),
            },
            CoreError::RunBusy {
                run: "r1".to_owned(),
            },
            CoreError::UnknownRun {
                run: "r1".to_owned(),
            },
            CoreError::RunFinished {
                run: "r1".to_owned(),
            },
            CoreError::Publish {
                path: forward.clone(),
                detail: said(&verbatim),
                left_over: Some(Box::new(left(&verbatim, &plain))),
            },
            CoreError::WorkerStart {
                program: format!(r"{ROOT}\tools\worker.exe"),
                detail: said(&plain),
            },
            CoreError::Cap {
                source: CapError::Unsupported,
            },
            CoreError::WorkerProtocol {
                detail: said(&verbatim),
            },
            CoreError::WorkerTimeout {
                detail: said(&plain),
            },
            CoreError::WorkerExited {
                status: "exit code 101".to_owned(),
                tail: said(&forward),
            },
            CoreError::WorkerOverMemory {
                held_mib: 4_097,
                allowed_mib: 4_096,
            },
            CoreError::SettingsOfAnotherAccount {
                command: said(&root),
            },
            CoreError::WorkerEvent {
                detail: said(&verbatim),
            },
            CoreError::CheckpointRefused {
                detail: said(&verbatim),
            },
            CoreError::EngineChanged {
                recorded: "burn 0.22.1".to_owned(),
                found: "burn 0.23.0".to_owned(),
            },
            CoreError::RunMismatch {
                run: "r1".to_owned(),
                detail: said(&plain),
            },
            CoreError::Settings {
                path: format!(r"{ROOT}\settings\trust.json"),
                detail: said(&plain),
            },
            CoreError::RequestTooLarge { bytes: 2, limit: 1 },
            CoreError::UnknownJob { job: 7 },
            CoreError::BlockFile {
                file: forward.clone(),
                reason: said(&verbatim),
                node: None,
            },
            CoreError::from(BlocksError::NotUsable {
                block: BlockId::new("my.block"),
                state: "a draft".to_owned(),
            }),
            CoreError::FinishUnproven {
                run: "r1".to_owned(),
                detail: said(&verbatim),
            },
            CoreError::DeviceChanged {
                recorded: "CPU (Burn Flex)".to_owned(),
                found: "a card".to_owned(),
            },
            CoreError::GraphChanged {
                file: forward.clone(),
            },
            CoreError::RecipeChanged {
                file: forward.clone(),
            },
            CoreError::DatasetInUse {
                dataset: "story".to_owned(),
                run: "r1".to_owned(),
            },
            CoreError::Invalid {
                what: format!("the path \"{plain}\""),
                reason: said(&forward),
            },
            CoreError::Worker(Failure::new("EL-WORKER-004", said(&verbatim))),
            CoreError::Format(FormatError::Read(ReadError::File {
                detail: "access denied".to_owned(),
            })),
            CoreError::Graph(GraphError::Format {
                detail: "a field is missing".to_owned(),
            }),
            CoreError::Layout(LayoutError::Format {
                detail: "a field is missing".to_owned(),
            }),
            CoreError::Path(PathError::Root {
                root: verbatim.clone(),
                shown: verbatim.clone(),
                detail: said(&plain),
            }),
            CoreError::Log(EventError::Line {
                line: 1,
                detail: "not an event".to_owned(),
            }),
            CoreError::Trust(TrustError::ReadOnly),
            CoreError::Verify(VerifyError::Path(PathError::Root {
                root: root.clone(),
                shown: root.clone(),
                detail: "gone".to_owned(),
            })),
            CoreError::Verify(VerifyError::Expected {
                found: "abc".to_owned(),
            }),
            CoreError::Verify(VerifyError::Io {
                path: verbatim.clone(),
                detail: said(&plain),
                shown: forward.clone(),
            }),
            CoreError::Verify(VerifyError::TooLarge {
                path: plain.clone(),
                limit: 1,
                shown: verbatim.clone(),
            }),
            CoreError::Verify(VerifyError::SizeMismatch {
                path: forward.clone(),
                shown: plain.clone(),
                expected: 1,
                found: 2,
            }),
            CoreError::Verify(VerifyError::ChecksumMismatch {
                path: verbatim.clone(),
                shown: forward.clone(),
                expected: "a".to_owned(),
                found: "b".to_owned(),
            }),
            CoreError::Read(ReadError::Syntax {
                detail: "expected a value".to_owned(),
            }),
            CoreError::Write(WriteError::Exists {
                path: verbatim.clone(),
                stage: WriteStage::TargetUnchanged,
                shown: plain.clone(),
                left_over: None,
            }),
            CoreError::Write(WriteError::NoFileName {
                path: plain.clone(),
                shown: forward.clone(),
            }),
            CoreError::Write(WriteError::Io {
                path: forward.clone(),
                operation: "renaming",
                detail: said(&verbatim),
                kind: std::io::ErrorKind::PermissionDenied,
                os_code: Some(5),
                stage: WriteStage::Unclear,
                attempts: 2,
                shown: verbatim.clone(),
                left_over: None,
            }),
            CoreError::Import(ImportError::UnknownFormat { found: None }),
            CoreError::Export(ExportError::TargetParent {
                shown: format!("{plain}\\export"),
                detail: said(&verbatim),
            }),
            CoreError::SeedGroup(SeedGroupError::GroupFile {
                group: "group-1".to_owned(),
                detail: said(&verbatim),
            }),
            CoreError::SeedGroup(SeedGroupError::MemberMismatch {
                group: "group-1".to_owned(),
                run: "r1".to_owned(),
                detail: said(&plain),
            }),
            CoreError::Evaluation(EvaluationError::UnknownSplit {
                dataset: "tiny".to_owned(),
                split: said(&plain),
                known: "train".to_owned(),
            }),
            CoreError::TryOut(TryOutError::Unknown {
                found: said(&plain),
                place: 1,
                known: said(&verbatim),
            }),
            CoreError::TryOut(TryOutError::NoCheckpoint {
                run: "r1".to_owned(),
                asked: Some(said(&forward)),
                known: "checkpoints/part1/step2.safetensors".to_owned(),
            }),
            CoreError::TryOut(TryOutError::OtherGraph {
                checkpoint: said(&plain),
                tensor: said(&forward),
            }),
            CoreError::BuiltIn(StdError::BuiltIn {
                file: "templates/tiny-mlp/recipes/default.json".to_owned(),
                detail: "it is missing".to_owned(),
            }),
            CoreError::Start(StartError::ModelFiles {
                name: "tiny".to_owned(),
                reason: said(&verbatim),
            }),
            CoreError::Start(StartError::TextForTokenizer {
                name: "tiny".to_owned(),
                dataset: said(&plain),
            }),
            CoreError::Start(StartError::ModelFileTaken {
                name: "tiny".to_owned(),
                file: forward.clone(),
            }),
            CoreError::OldProject(OldProjectError::NotRecognized {
                folder: verbatim.clone(),
            }),
            CoreError::OldProject(OldProjectError::TakenNotOpened {
                folder: root.clone(),
                reason: said(&verbatim),
                left_over: Vec::new(),
            }),
            CoreError::from(LegacyError::Cancelled),
            CoreError::TrainingKind(TrainingKindError::NotPairs {
                dataset: said(&plain),
            }),
            CoreError::TrainingKind(TrainingKindError::PlaceOfPairs {
                file: forward.clone(),
                expected: "data/pairs.json".to_owned(),
            }),
            CoreError::TrainingKind(TrainingKindError::PairsForTokenIds {
                run: "run-1".to_owned(),
                learned: said(&verbatim),
                dataset: said(&plain),
            }),
            CoreError::TrainingKind(TrainingKindError::PairsForTokenizer {
                model: "tiny".to_owned(),
                dataset: said(&plain),
            }),
            CoreError::Agent(AgentError::ChangeFailed {
                reason: said(&verbatim),
                after: Vec::new(),
            }),
            CoreError::Agent(AgentError::OtherChange {
                reason: said(&plain),
            }),
            CoreError::Away(AwayError::GoesOn {
                machine: "lab".to_owned(),
                reason: said(&verbatim),
            }),
            CoreError::RunRemoval(RunRemovalError::Foreign {
                run: "run-1".to_owned(),
                file: verbatim.clone(),
            }),
            CoreError::RunRemoval(RunRemovalError::Protected {
                run: "run-1".to_owned(),
                file: forward.clone(),
            }),
            CoreError::RunRemoval(RunRemovalError::HeldOpen {
                run: "run-1".to_owned(),
                file: plain.clone(),
                reason: said(&verbatim),
            }),
            CoreError::RunRemoval(RunRemovalError::MayCompute {
                run: said(&plain),
                machine: "lab".to_owned(),
            }),
            CoreError::from(DataError::NotText {
                dataset: "pets".to_owned(),
            }),
            CoreError::LeftBehind {
                error: Box::new(CoreError::Settings {
                    path: verbatim.clone(),
                    detail: said(&plain),
                }),
                left_over: vec![left(&forward, &verbatim)],
            },
            CoreError::Shortened {
                code: "EL-IR-231".to_owned(),
                message: said(&verbatim),
                node: None,
                graph_problem: false,
                left_over: vec![left(&plain, &verbatim)],
            },
        ]
    }

    /// A temporary file at `path` that stayed, shown as `shown`, whose reason names `path`
    /// again: the name it shows is set by whoever made it, so it may hold a path.
    fn left(path: &str, shown: &str) -> LeftOver {
        LeftOver {
            path: path.to_owned(),
            shown: shown.to_owned(),
            reason: format!("the file \"{path}\" is in use"),
            kind: std::io::ErrorKind::PermissionDenied,
            os_code: Some(32),
        }
    }

    /// Stops compiling when a kind of error is added: it needs an example above.
    fn listed(error: &CoreError) -> &'static str {
        match error {
            CoreError::Io { .. } => "Io",
            CoreError::NotAProject { .. } => "NotAProject",
            CoreError::FolderNotEmpty { .. } => "FolderNotEmpty",
            CoreError::UnknownTemplate { .. } => "UnknownTemplate",
            CoreError::RunBusy { .. } => "RunBusy",
            CoreError::UnknownRun { .. } => "UnknownRun",
            CoreError::RunFinished { .. } => "RunFinished",
            CoreError::Publish { .. } => "Publish",
            CoreError::WorkerStart { .. } => "WorkerStart",
            CoreError::Cap { .. } => "Cap",
            CoreError::WorkerProtocol { .. } => "WorkerProtocol",
            CoreError::WorkerTimeout { .. } => "WorkerTimeout",
            CoreError::WorkerExited { .. } => "WorkerExited",
            CoreError::WorkerOverMemory { .. } => "WorkerOverMemory",
            CoreError::SettingsOfAnotherAccount { .. } => "SettingsOfAnotherAccount",
            CoreError::WorkerEvent { .. } => "WorkerEvent",
            CoreError::CheckpointRefused { .. } => "CheckpointRefused",
            CoreError::EngineChanged { .. } => "EngineChanged",
            CoreError::RunMismatch { .. } => "RunMismatch",
            CoreError::Settings { .. } => "Settings",
            CoreError::RequestTooLarge { .. } => "RequestTooLarge",
            CoreError::UnknownJob { .. } => "UnknownJob",
            CoreError::BlockFile { .. } => "BlockFile",
            CoreError::Blocks { .. } => "Blocks",
            CoreError::FinishUnproven { .. } => "FinishUnproven",
            CoreError::DeviceChanged { .. } => "DeviceChanged",
            CoreError::GraphChanged { .. } => "GraphChanged",
            CoreError::RecipeChanged { .. } => "RecipeChanged",
            CoreError::DatasetInUse { .. } => "DatasetInUse",
            CoreError::Invalid { .. } => "Invalid",
            CoreError::Worker(_) => "Worker",
            CoreError::Format(_) => "Format",
            CoreError::Graph(_) => "Graph",
            CoreError::Layout(_) => "Layout",
            CoreError::Path(_) => "Path",
            CoreError::Log(_) => "Log",
            CoreError::Trust(_) => "Trust",
            CoreError::Verify(_) => "Verify",
            CoreError::Read(_) => "Read",
            CoreError::Write(_) => "Write",
            CoreError::Import(_) => "Import",
            CoreError::Export(_) => "Export",
            CoreError::SeedGroup(_) => "SeedGroup",
            CoreError::Evaluation(_) => "Evaluation",
            CoreError::TryOut(_) => "TryOut",
            CoreError::BuiltIn(_) => "BuiltIn",
            CoreError::Start(_) => "Start",
            CoreError::TrainingKind(_) => "TrainingKind",
            CoreError::Agent(_) => "Agent",
            CoreError::Away(_) => "Away",
            CoreError::RunRemoval(_) => "RunRemoval",
            CoreError::Data(_) => "Data",
            CoreError::OldProject(_) => "OldProject",
            CoreError::LeftBehind { .. } => "LeftBehind",
            CoreError::Shortened { .. } => "Shortened",
        }
    }

    #[test]
    fn every_kind_of_error_names_the_project_as_given_or_relative_to_it() {
        let errors = every_kind();
        let mut kinds: Vec<&str> = errors.iter().map(listed).collect();
        kinds.dedup();
        assert_eq!(
            kinds.len(),
            55,
            "every kind of error has an example: {kinds:?}"
        );
        for error in errors {
            let code = error.code().to_owned();
            let relative = error.clone().name_folder(Path::new(ROOT), ".");
            assert_eq!(relative.code(), code);
            let message = relative.to_string();
            assert!(!message.contains(USER), "{code}: {message}");
            let given = error.name_folder(Path::new(ROOT), "lab").to_string();
            assert!(!given.contains(USER), "{code}: {given}");
        }
    }

    #[test]
    fn every_kind_of_error_is_bounded_as_it_is_formatted() {
        for mut error in every_kind() {
            for text in error.texts_mut() {
                *text = "\u{1b}[2J\r".repeat(20_000);
            }
            assert_bounded(error.bounded(8_192, &crate::KnownFolders::default()));
        }
    }

    /// Fails if `error`, as it is formatted, is longer than 8192 bytes or holds a control
    /// character other than a line break or a tab, or if its code has more than 64 bytes.
    fn assert_bounded(error: CoreError) {
        let code = error.code().to_owned();
        assert!(code.len() <= 64, "a code of {} bytes", code.len());
        assert!(
            !code.chars().any(char::is_control),
            "a control character in a code"
        );
        let message = error.to_string();
        let shown = &code[..code.len().min(80)];
        assert!(message.len() <= 8_192, "{shown}: {} bytes", message.len());
        assert!(
            !message
                .chars()
                .any(|character| character.is_control() && !matches!(character, '\n' | '\t')),
            "{shown}: a control character passed"
        );
    }

    /// Errors of other crates, and of the core where a text is not a path, each with `text`
    /// in every text it has: the core does not reach into them to name or clean a text.
    fn holding_in_every_text(text: &str) -> Vec<CoreError> {
        vec![
            CoreError::Log(EventError::Line {
                line: 1,
                detail: text.to_owned(),
            }),
            CoreError::Log(EventError::Invalid {
                line: 1,
                field: "device",
                reason: text.to_owned(),
            }),
            CoreError::Log(EventError::Read(ReadError::Syntax {
                detail: text.to_owned(),
            })),
            CoreError::Graph(GraphError::Format {
                detail: text.to_owned(),
            }),
            CoreError::from(BlocksError::NotUsable {
                block: BlockId::new(text),
                state: text.to_owned(),
            }),
            CoreError::Read(ReadError::DuplicateKey {
                key: text.to_owned(),
            }),
            CoreError::Read(ReadError::File {
                detail: text.to_owned(),
            }),
            CoreError::Format(FormatError::Invalid {
                file: easylabs_ir::FileKind::Recipe,
                field: text.to_owned(),
                reason: text.to_owned(),
            }),
            CoreError::Format(FormatError::Toml {
                file: easylabs_ir::FileKind::Project,
                detail: text.to_owned(),
            }),
            CoreError::Path(PathError::Root {
                root: text.to_owned(),
                shown: text.to_owned(),
                detail: text.to_owned(),
            }),
            CoreError::Verify(VerifyError::Expected {
                found: text.to_owned(),
            }),
            CoreError::Verify(VerifyError::ChecksumMismatch {
                shown: text.to_owned(),
                path: text.to_owned(),
                expected: text.to_owned(),
                found: text.to_owned(),
            }),
            CoreError::Import(ImportError::UnknownFormat {
                found: Some(text.to_owned()),
            }),
            CoreError::Import(ImportError::Malformed {
                format: "graph",
                detail: text.to_owned(),
            }),
            CoreError::Cap {
                source: CapError::Os {
                    operation: "capping",
                    detail: text.to_owned(),
                },
            },
            CoreError::from(DataError::Io {
                path: text.to_owned(),
                operation: "listing the folder",
                detail: text.to_owned(),
            }),
            CoreError::Worker(Failure::new(text.to_owned(), text.to_owned())),
            CoreError::UnknownTemplate {
                template: text.to_owned(),
                known: "tiny-bytes".to_owned(),
            },
        ]
    }

    /// The errors of the files of a project hold what a file says; the core bounds them
    /// too, whatever they hold and however they are formatted.
    #[test]
    fn errors_of_other_crates_are_bounded_as_they_are_formatted() {
        let dirty = "\u{1b}[2J\r\u{7}x".repeat(150_000);
        let errors = holding_in_every_text(&dirty);
        for error in errors {
            assert_bounded(error.bounded(8_192, &crate::KnownFolders::default()));
        }
    }

    #[test]
    fn paths_inside_the_project_are_named_relative_to_it() {
        let error = CoreError::Io {
            operation: "reading the folder",
            path: r"\\?\C:\Users\someone\lab\runs".to_owned(),
            detail: "denied".to_owned(),
        };
        assert_eq!(
            error.clone().name_folder(Path::new(ROOT), ".").to_string(),
            "reading the folder \"runs\" failed: denied"
        );
        assert_eq!(
            error.name_folder(Path::new(ROOT), "lab").to_string(),
            "reading the folder \"lab\\runs\" failed: denied"
        );
    }

    /// What a password in the name of a folder of the machine looks like; it must never
    /// reach a message.
    const MARKER: &str = "PASSWORT-7f3a";

    /// A folder of the machine whose name holds [`MARKER`], characters that cleaning
    /// changes (a control character, marks that turn text around or hide) and that is long
    /// enough to be cut.
    fn private_folder() -> String {
        format!(
            "C:\\Users\\{MARKER}\u{202e}\u{61c}\u{2060}\u{7}x\\{}\\EasyLabs",
            "deep".repeat(40)
        )
    }

    /// The ways a message may write `folder`: as it is, in other letters with the other
    /// separator, and with the prefix of resolved paths.
    fn written(folder: &str, way: usize) -> String {
        match way % 3 {
            0 => folder.to_owned(),
            1 => folder.to_uppercase().replace('\\', "/"),
            _ => format!(r"\\?\{folder}"),
        }
    }

    /// Fails if `error` names the private folder in its message or its code.
    fn assert_private(error: &CoreError, what: &str) {
        let message = error.to_string();
        for shown in [message.as_str(), error.code()] {
            let upper = shown.to_uppercase();
            assert!(
                !upper.contains(MARKER) && !upper.contains("PASSWORT"),
                "{what}: {message:?}"
            );
        }
    }

    /// Every kind of error, with a path inside a folder of the machine in every text it has,
    /// written in each way and preceded by so much text that the cut falls before, inside
    /// and after the name of the folder: the folder is named before anything is cleaned or
    /// cut, and the message never names it.
    #[test]
    fn no_kind_of_error_names_a_folder_of_the_machine_wherever_it_is_cut() {
        let folder = private_folder();
        let folders = crate::KnownFolders::default().with(Path::new(&folder), "<settings folder>");
        let max = 1_024;
        let mut checked = 0;
        for pad in (0..=max + folder.len()).step_by(7) {
            let text = format!(
                "{} \"{}\\trust.json\"",
                "a".repeat(pad),
                written(&folder, pad)
            );
            let mut errors = every_kind();
            for error in &mut errors {
                for slot in error.texts_mut() {
                    slot.clone_from(&text);
                }
            }
            errors.extend(holding_in_every_text(&text));
            for error in errors {
                let what = format!("{} at {pad}", error.code());
                let shown = error.bounded(max, &folders);
                assert!(shown.to_string().len() <= max, "{what}");
                assert_private(&shown, &what);
                checked += 1;
            }
        }
        assert!(checked > 5_000, "{checked} errors checked");
    }

    /// A folder the core does not know is not named; the hidden characters of a folder it
    /// knows are no reason to miss it.
    #[test]
    fn a_known_folder_with_hidden_characters_in_its_name_is_named_in_every_kind_of_error() {
        let folder = private_folder();
        let folders = crate::KnownFolders::default().with(Path::new(&folder), "<settings folder>");
        let text = format!("\"{folder}\\trust.json\"");
        let mut errors = every_kind();
        for error in &mut errors {
            for slot in error.texts_mut() {
                slot.clone_from(&text);
            }
        }
        errors.extend(holding_in_every_text(&text));
        for error in errors {
            let what = error.code().to_owned();
            let shown = error.bounded(MAX_SHOWN, &folders);
            assert_private(&shown, &what);
        }
    }

    /// The most bytes the core passes on of a message.
    const MAX_SHOWN: usize = 8_192;

    /// An error shortened as it is passed on keeps the node it concerns and whether a check
    /// of a graph reports it.
    #[test]
    fn a_shortened_error_keeps_its_node_and_its_kind() {
        let node = NodeId::new("dense");
        let worker = CoreError::Worker(Failure {
            code: format!("EL-{}-001", "X".repeat(100)),
            message: "the node cannot be built".to_owned(),
            node: Some(node.clone()),
            cause: None,
        });
        let shown = worker.bounded(MAX_SHOWN, &crate::KnownFolders::default());
        assert!(matches!(shown, CoreError::Shortened { .. }), "{shown:?}");
        assert_eq!(shown.node(), Some(&node));
        assert!(shown.is_graph_problem());
        let graph = CoreError::Graph(GraphError::Format {
            detail: "x".repeat(MAX_SHOWN * 2),
        });
        let shown = graph.bounded(MAX_SHOWN, &crate::KnownFolders::default());
        assert!(matches!(shown, CoreError::Shortened { .. }), "{shown:?}");
        assert_eq!(shown.code(), "EL-IR-101");
        assert!(shown.is_graph_problem());
        let dangling = CoreError::Graph(GraphError::DanglingInput {
            node: node.clone(),
            input: "x".to_owned(),
            target: "y".repeat(MAX_SHOWN * 2),
        });
        assert_eq!(Failure::from(&dangling).node, Some(node.clone()));
        let shown = dangling.bounded(MAX_SHOWN, &crate::KnownFolders::default());
        assert!(matches!(shown, CoreError::Shortened { .. }), "{shown:?}");
        assert_eq!(shown.node(), Some(&node));
        let other = CoreError::Io {
            operation: "reading",
            path: "x".repeat(MAX_SHOWN * 2),
            detail: String::new(),
        };
        let shown = other.bounded(64, &crate::KnownFolders::default());
        assert!(!shown.is_graph_problem());
        assert_eq!(shown.node(), None);
    }

    /// A worker of an earlier version knows no causes. What it writes is read, and a failure
    /// that names none is written as that version did.
    #[test]
    fn a_failure_without_a_cause_is_written_as_before() {
        let text = "{\"code\":\"EL-API-232\",\"message\":\"no\",\"node\":null}";
        let failure: Failure = serde_json::from_str(text).unwrap();
        assert_eq!(failure.cause, None);
        assert_eq!(serde_json::to_string(&failure).unwrap(), text);
        let caused = Failure {
            cause: Some("EL-REMOTE-121".to_owned()),
            ..failure
        };
        let written = serde_json::to_string(&caused).unwrap();
        assert_eq!(serde_json::from_str::<Failure>(&written).unwrap(), caused);
    }

    /// An error after which temporary files stay keeps them when it is shortened as it is
    /// passed on: each with its full path, for whoever removes it later, and with the name
    /// it shows and its reason named and cleaned like the message.
    #[test]
    fn a_shortened_error_keeps_the_temporary_files_that_stay_after_it() {
        let folder = private_folder();
        let folders = crate::KnownFolders::default().with(Path::new(&folder), "<settings folder>");
        let temporary = format!("{folder}\\trust.json.easylabs-tmp");
        let mut stays = left(&temporary, &temporary);
        stays.reason = format!("\u{1b}[2J{}", stays.reason);
        // The texts of this error are cut one by one, and it stays what it is.
        let cut = CoreError::Settings {
            path: format!("{folder}\\trust.json"),
            detail: "x".repeat(MAX_SHOWN * 2),
        };
        // What this one holds is not cut, so only its message is passed on.
        let replaced = CoreError::Graph(GraphError::Format {
            detail: "x".repeat(MAX_SHOWN * 2),
        });
        for (error, code, stays_what_it_is) in
            [(cut, "EL-CORE-018", true), (replaced, "EL-IR-101", false)]
        {
            let error = CoreError::LeftBehind {
                error: Box::new(error),
                left_over: vec![stays.clone()],
            };
            let shown = error.bounded(MAX_SHOWN, &folders);
            if stays_what_it_is {
                assert!(matches!(shown, CoreError::LeftBehind { .. }), "{shown:?}");
            } else {
                assert!(matches!(shown, CoreError::Shortened { .. }), "{shown:?}");
            }
            assert!(shown.to_string().len() <= MAX_SHOWN, "{code}");
            assert_eq!(shown.code(), code);
            let left = shown.left_over();
            assert_eq!(left.len(), 1, "{shown:?}");
            assert_eq!(left[0].path, temporary);
            for text in [&left[0].shown, &left[0].reason] {
                assert!(!text.to_uppercase().contains(MARKER), "{text:?}");
                assert!(!text.chars().any(char::is_control), "{text:?}");
            }
            assert_private(&shown, code);
        }
    }
}
