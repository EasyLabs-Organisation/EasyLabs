//! The codes of the failures the worker finds itself. Failures of the engine, the formula
//! language and the file formats keep their own codes.

/// The order could not be read, or it states another protocol version.
pub const PROTOCOL: &str = "EL-WORKER-001";
/// The engine stopped with an internal error (a panic) and was caught.
pub const PANIC: &str = "EL-WORKER-002";
/// A copy in the run folder is not the file the core recorded.
pub const COPY_CHANGED: &str = "EL-WORKER-003";
/// The data of the recipe cannot be used for training.
pub const DATA: &str = "EL-WORKER-004";
/// Memory the worker needs is not available under its cap.
pub const MEMORY: &str = "EL-WORKER-005";
/// The graph does not have the token input the data is fed into.
pub const GRAPH: &str = "EL-WORKER-006";
/// A checkpoint or another large file a run saves is larger than the safety profile allows.
pub const CHECKPOINT: &str = "EL-WORKER-007";
/// The checkpoint to continue from does not hold the steps the order states.
pub const RESUME: &str = "EL-WORKER-008";
/// A block file of the project cannot be used.
pub const BLOCK: &str = "EL-WORKER-009";
/// A file could not be read or written.
pub const IO: &str = "EL-WORKER-010";
/// The engine counts the steps of a run otherwise than the run: the step it reports or the
/// steps it holds after a step do not follow from the steps before.
pub const STEP_COUNT: &str = "EL-WORKER-011";
/// The data of an evaluation cannot be used: the split holds fewer sequences than one batch
/// of the recipe, or the checkpoint to evaluate does not hold the steps the order states.
pub const EVALUATION: &str = "EL-WORKER-012";
/// The checkpoint a run is to start from does not hold a model of its own: it belongs to a
/// run with an adapter.
pub const START_CHECKPOINT: &str = "EL-WORKER-014";
/// The configuration of the model a run is to start from describes no model the engine
/// builds.
pub const START_CONFIG: &str = "EL-WORKER-015";
/// The graph of the run is not the graph of the model it is to start from.
pub const START_GRAPH: &str = "EL-WORKER-016";
/// An adapter cannot be merged into its model: the run trained none, or its checkpoint holds
/// other steps than the log recorded.
pub const ADAPTER: &str = "EL-WORKER-017";
/// The data of a run on preference pairs cannot be used: the dataset holds no pairs, a pair
/// does not fit the model, or the saved reference belongs to other pairs.
pub const PREFERENCE_DATA: &str = "EL-WORKER-018";
/// The graph holds a block that training on preference pairs is not offered for.
pub const PREFERENCE_GRAPH: &str = "EL-WORKER-019";
/// A model cannot be tried out: the input does not fit it, its first output holds no score
/// per possible answer, or its checkpoint holds other steps than the log recorded.
pub const TRY_OUT: &str = "EL-WORKER-021";
/// A block of the model keeps values between the steps of its run, which cannot be put into
/// a model that is tried out.
pub const KEPT_STATE: &str = "EL-WORKER-022";
/// A command of a remote run was called with arguments it does not understand.
pub const REMOTE_ARGUMENTS: &str = "EL-WORKER-030";
/// The order of a remote run is missing, cannot be read or belongs to another run.
pub const REMOTE_ORDER: &str = "EL-WORKER-031";
/// A remote run was cancelled before it began, so it does not begin.
pub const REMOTE_CANCELLED: &str = "EL-WORKER-032";
/// A remote run was started before and is not started twice.
pub const REMOTE_STARTED: &str = "EL-WORKER-033";
/// The process of a remote run could not be started.
pub const REMOTE_START: &str = "EL-WORKER-034";
/// The event file of a remote run is missing, or it is not the one that was read before.
pub const REMOTE_EVENTS: &str = "EL-WORKER-035";
