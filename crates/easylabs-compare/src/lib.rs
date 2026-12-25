//! The logic behind the Compare area of EasyLabs.
//!
//! The crate reads finished or running runs and computes. It has no interface and trains
//! nothing. Everything it reads is untrusted: an event log may be torn or empty, numbers may
//! not be finite, step counts may run backwards, files may be huge. Such input ends in an
//! [`CompareError`] with a stable code `EL-CMP-<NNN>`, or in a result that says what could
//! not be done, and never in a panic. Every bound is a field of [`CompareLimits`] or of an
//! options type; none is built into the code.
//!
//! # What it does
//!
//! - **Summarize a run.** [`RunRecord::new`] takes the manifest, the recipe, the graph and
//!   the event log of a run, checks the manifest against the limits that apply on this
//!   machine (given by the caller), checks that they belong together, and gives the
//!   [`RunSummary`] (state, steps, first, last and best loss, last learning rate,
//!   checkpoints, interruptions and resumes, a torn last line) and the loss curve
//!   ([`LossCurve`]), optionally smoothed ([`Smoothing`]) and thinned for display without
//!   losing a peak ([`CurveOptions`]). [`summarize`] and [`RunHistory`] do the same for a
//!   log and a manifest alone; [`read_event_log`] reads a log within a size limit.
//! - **Tell what differs.** [`diff_recipes`], [`diff_graphs`], [`diff_manifests`] and
//!   [`diff_runs`] give the changed, added and removed parameters, nodes, connections,
//!   blocks and block sources, data, seed and device as data. [`RunDiff::describe`] words
//!   them: "These two runs differ only in the learning rate (0.001 against 0.003)."
//! - **Compare runs.** [`compare`] and [`compare_runs`] check that the runs are comparable
//!   (same data, same number of steps, same loss), read the losses at the same step, the
//!   area under each curve and who leads where, and judge each pair of variants. A
//!   difference between variants of one run each is "not established". With several runs per
//!   variant (different seeds) it gives mean, spread and an interval, and says whether the
//!   variants differ; see [`welch`] for the method and why. [`Comparison::reading`] says how
//!   that verdict is to be shown and when a variant may be called better, and
//!   [`Comparison::numbers`] gives the numbers to say it with.
//! - **Repeat with seeds.** [`summarize_seeds`] gives mean, spread and the interval of the
//!   mean of one value, such as the loss on held-out data, over runs that differ only in
//!   their seed, and names every run it does not count; [`compare_seed_groups`] compares two
//!   such groups, paired by seed where they share all seeds, if their values were measured in
//!   the same way.
//! - **Report.** [`Comparison::to_json`] and [`Comparison::to_markdown`] write the result,
//!   deterministically.

#![deny(missing_docs)]
mod compare;
mod curve;
mod decimate;
mod diff;
mod error;
mod error_fields;
mod exact;
mod history;
mod limits;
mod log_file;
mod method;
mod options;
mod record;
mod seeds;
mod smoothing;
mod stats;
mod student_t;
mod sum;
mod summary;
mod text;

pub use compare::{
    BlockReason, Blocker, Caveat, CompareOptions, Comparison, Design, Judgement, LeadSpan,
    NotEstablishedReason, PairNumbers, PairVerdict, PairedMeans, Reading, Results, RunScore,
    ScoreKind, StepRow, StepValue, Variant, VariantDifference, VariantReport, compare,
    compare_runs,
};
pub use curve::{CurveOptions, CurvePoint, LossCurve, Sample};
pub use diff::{
    BlockCountChange, BlockRole, BlockUseChange, ConnectionChange, DiffArea, DiffOptions,
    Difference, DifferenceKind, EnvironmentDiff, GraphDiff, IdChange, NodeChange, NodeSummary,
    OutputsChange, ParamChange, PortChange, RecipeDiff, RunDiff, SettingChange, SourceChange,
    SourceDiff, ValueChange, diff_graphs, diff_manifests, diff_recipes, diff_runs,
};
pub use error::CompareError;
pub use history::{RunHistory, summarize};
pub use limits::CompareLimits;
pub use log_file::{parse_event_log, read_event_log};
pub use method::{Correction, Distribution, Estimate, Method, Sides, SpreadFormula};
pub use options::ReportOptions;
pub use record::RunRecord;
pub use seeds::{
    CountedRun, LeftOutReason, LeftOutRun, MIN_RUNS_FOR_INTERVAL, SeedGroupComparison,
    SeedNoInterval, SeedNotJudged, SeedOutcome, SeedRun, SeedRunState, SeedSummary,
    compare_seed_groups, design_for_seed_groups, summarize_seeds,
};
pub use smoothing::Smoothing;
pub use stats::{DifferenceInterval, GroupStats, Interval, NoInterval, describe, paired, welch};
pub use student_t::student_t_critical;
pub use summary::{CheckpointInfo, Failure, RunState, RunSummary, Segment, SegmentEnd};
