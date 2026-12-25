//! Why an input of this crate was refused. Each kind has a stable code.

use easylabs_ir::{EventError, FormatError, GraphError, ReadError};

/// Why a log, a record, an option or a comparison was refused.
///
/// Every input of this crate is untrusted: a log may be empty, torn, or written by a
/// worker that crashed; numbers may not be finite; step counts may run backwards. All of it
/// ends here as one of these errors and never as a panic.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CompareError {
    /// The event log holds no event at all.
    #[error("the event log is empty: it holds no event")]
    EmptyLog,
    /// The event log is larger than the caller allows.
    #[error("the event log is {found} bytes long, the limit is {maximum}")]
    LogTooLarge {
        /// The size of the log in bytes.
        found: u64,
        /// The largest accepted size in bytes.
        maximum: u64,
    },
    /// The event log holds more events than the caller allows.
    #[error("the event log holds {found} events, the limit is {maximum}")]
    TooManyEvents {
        /// The number of events.
        found: usize,
        /// The largest accepted number.
        maximum: usize,
    },
    /// An event holds a number that is not finite.
    #[error("event {event} holds a number that is not finite: its field \"{field}\"")]
    NonFinite {
        /// The position of the event in the log, counted from 1.
        event: usize,
        /// The field.
        field: &'static str,
    },
    /// The step counter of an event does not go forward.
    #[error(
        "event {event} states step {found}, but step {previous} was already reached: \
         step counts must not run backwards"
    )]
    StepsNotIncreasing {
        /// The position of the event in the log, counted from 1.
        event: usize,
        /// The step reached before.
        previous: u64,
        /// The step the event states.
        found: u64,
    },
    /// A start resumes at a step the run never reached.
    #[error("event {event} resumes at step {found}, but the run only reached step {reached}")]
    ResumeAhead {
        /// The position of the event in the log, counted from 1.
        event: usize,
        /// The step the start states.
        found: u64,
        /// The last step the run reached before.
        reached: u64,
    },
    /// An event states a step beyond the number of steps the recipe plans.
    #[error("event {event} states step {found}, but the recipe plans {planned} steps")]
    BeyondPlan {
        /// The position of the event in the log, counted from 1.
        event: usize,
        /// The step the event states.
        found: u64,
        /// The number of steps of the recipe.
        planned: u64,
    },
    /// The log or the manifest belongs to another run than its partner.
    #[error("the log is of run \"{found}\", the manifest is of run \"{expected}\"")]
    RunIdMismatch {
        /// The run the manifest names.
        expected: String,
        /// The run a start event of the log names.
        found: String,
    },
    /// A recipe or a graph is not the one the manifest pins.
    #[error("the {what} does not match the fingerprint the manifest pins")]
    PinMismatch {
        /// What was handed in: `recipe` or `graph`.
        what: &'static str,
    },
    /// The manifest or the recipe is invalid in its values.
    #[error("the {what} is invalid: {source}")]
    InvalidFile {
        /// Which file: `run manifest` or `recipe`.
        what: &'static str,
        /// What the check of the format said.
        #[source]
        source: FormatError,
    },
    /// The graph cannot be fingerprinted.
    #[error("the graph cannot be fingerprinted: {0}")]
    Graph(#[source] GraphError),
    /// The graph holds more nodes than the caller allows.
    #[error("the graph holds {found} nodes, the limit is {maximum}")]
    GraphTooLarge {
        /// The number of nodes.
        found: usize,
        /// The largest accepted number.
        maximum: usize,
    },
    /// Two nodes of a graph carry the same id.
    #[error("the graph holds the node \"{node}\" twice")]
    DuplicateNode {
        /// The id, shortened if it is long.
        node: String,
    },
    /// The smoothing asked for makes no sense.
    #[error("the smoothing is invalid: {reason}")]
    InvalidSmoothing {
        /// What is wrong.
        reason: &'static str,
    },
    /// The point budget of a thinned curve is too small to keep a peak.
    #[error("a curve needs a budget of at least {minimum} points, {found} were asked for")]
    InvalidPointBudget {
        /// The budget asked for.
        found: usize,
        /// The smallest budget that keeps the ends and one low and one high point.
        minimum: usize,
    },
    /// A loss curve breaks its rule: finite values on strictly rising steps.
    #[error("the loss curve is invalid at point {point}: {reason}")]
    InvalidCurve {
        /// The position of the point, counted from 1.
        point: usize,
        /// What is wrong.
        reason: &'static str,
    },
    /// An option of a comparison makes no sense.
    #[error("the option \"{option}\" is invalid: {reason}")]
    InvalidOption {
        /// The option.
        option: &'static str,
        /// What is wrong.
        reason: &'static str,
    },
    /// A comparison needs more variants than were handed in.
    #[error("a comparison needs at least 2 variants, {found} were handed in")]
    TooFewVariants {
        /// The number of variants.
        found: usize,
    },
    /// More variants than the caller allows.
    #[error("{found} variants were handed in, the limit is {maximum}")]
    TooManyVariants {
        /// The number of variants.
        found: usize,
        /// The largest accepted number.
        maximum: usize,
    },
    /// More runs than the caller allows.
    #[error("{found} runs were handed in, the limit is {maximum}")]
    TooManyRuns {
        /// The number of runs.
        found: usize,
        /// The largest accepted number.
        maximum: usize,
    },
    /// A variant holds no run.
    #[error("the variant \"{label}\" holds no run")]
    EmptyVariant {
        /// The label of the variant, shortened if it is long.
        label: String,
    },
    /// Two variants carry the same label, or a label is empty.
    #[error("the variant label \"{label}\" is empty or used twice")]
    InvalidLabel {
        /// The label, shortened if it is long.
        label: String,
    },
    /// One run was handed in twice. It would count as two independent runs.
    #[error("the run \"{run_id}\" was handed in twice")]
    DuplicateRun {
        /// The run, shortened if it is long.
        run_id: String,
    },
    /// A number of the result is not finite, for example because a sum overflowed.
    #[error("the result \"{what}\" is not a finite number")]
    NotFiniteResult {
        /// What was computed.
        what: &'static str,
    },
    /// The end event of a run states another loss for its last step than the step event
    /// of the same step: the log contradicts itself.
    #[error(
        "event {event} ends the run at step {step} with a loss of {end_loss}, but step {step} \
         logged a loss of {step_loss}"
    )]
    ConflictingEndLoss {
        /// The position of the end event in the log, counted from 1.
        event: usize,
        /// The step both events are about.
        step: u64,
        /// The loss the step event logged.
        step_loss: f64,
        /// The loss the end event states.
        end_loss: f64,
    },
    /// A group has no spread at all, so an interval built from its spread is not defined.
    #[error("{group} has no spread: every value is the same, so no interval can be formed")]
    NoSpread {
        /// Which group: the first, the second, both, or the differences of the pairs.
        group: &'static str,
    },
    /// The statistics could not be computed.
    #[error("the statistics could not be computed: {reason}")]
    Statistics {
        /// What went wrong.
        reason: &'static str,
    },
    /// The log file could not be read.
    #[error("the event log could not be read: {0}")]
    Read(#[source] ReadError),
    /// The log is damaged: a complete line is not an event, or events are out of order.
    #[error("the event log is damaged: {0}")]
    Event(#[source] EventError),
    /// The result cannot be written as JSON.
    #[error("the result cannot be written as JSON: {detail}")]
    Serialize {
        /// What the writer said.
        detail: String,
    },
    /// A group of runs that differ only in their seed holds no run.
    #[error("the group of seeds holds no run")]
    EmptySeedGroup,
    /// A group of runs that differ only in their seed holds a seed twice.
    #[error("the seed {seed} appears twice in the group")]
    DuplicateSeed {
        /// The seed.
        seed: u64,
    },
}

impl CompareError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::EmptyLog => "EL-CMP-001",
            Self::LogTooLarge { .. } => "EL-CMP-002",
            Self::TooManyEvents { .. } => "EL-CMP-003",
            Self::NonFinite { .. } => "EL-CMP-004",
            Self::StepsNotIncreasing { .. } => "EL-CMP-005",
            Self::ResumeAhead { .. } => "EL-CMP-006",
            Self::BeyondPlan { .. } => "EL-CMP-007",
            Self::RunIdMismatch { .. } => "EL-CMP-008",
            Self::PinMismatch { .. } => "EL-CMP-009",
            Self::InvalidFile { .. } => "EL-CMP-010",
            Self::Graph(_) => "EL-CMP-011",
            Self::GraphTooLarge { .. } => "EL-CMP-012",
            Self::DuplicateNode { .. } => "EL-CMP-013",
            Self::InvalidSmoothing { .. } => "EL-CMP-014",
            Self::InvalidPointBudget { .. } => "EL-CMP-015",
            Self::InvalidCurve { .. } => "EL-CMP-016",
            Self::InvalidOption { .. } => "EL-CMP-017",
            Self::TooFewVariants { .. } => "EL-CMP-018",
            Self::TooManyVariants { .. } => "EL-CMP-019",
            Self::TooManyRuns { .. } => "EL-CMP-020",
            Self::EmptyVariant { .. } => "EL-CMP-021",
            Self::InvalidLabel { .. } => "EL-CMP-022",
            Self::DuplicateRun { .. } => "EL-CMP-023",
            Self::NotFiniteResult { .. } => "EL-CMP-024",
            Self::Statistics { .. } => "EL-CMP-025",
            Self::Read(_) => "EL-CMP-026",
            Self::Event(_) => "EL-CMP-027",
            Self::Serialize { .. } => "EL-CMP-028",
            Self::NoSpread { .. } => "EL-CMP-029",
            Self::ConflictingEndLoss { .. } => "EL-CMP-030",
            Self::EmptySeedGroup => "EL-CMP-031",
            Self::DuplicateSeed { .. } => "EL-CMP-032",
        }
    }
}

/// Fails with [`CompareError::NotFiniteResult`] unless `value` is finite.
pub(crate) fn finite(value: f64, what: &'static str) -> Result<f64, CompareError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(CompareError::NotFiniteResult { what })
    }
}
