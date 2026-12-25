//! The acceptance check: what every block has to pass before a library shows it.
//!
//! A block of any kind and any origin is checked the same way, by running its example. A
//! check that lets a wrong block pass is the worst fault this part can have, so the check
//! holds a block to rules, not to examples of faults. The first rule a block breaks ends
//! the check; its error names the rule.
//!
//! # Rules
//!
//! 1. **Shape.** Every run returns the outputs the shape check of the block announced, of
//!    the announced types and shapes, and what its kind requires of them, such as token ids
//!    within the vocabulary. ([`CheckError::Shape`])
//! 2. **Finite.** No result of any run is infinite or not a number: not the output of a
//!    run, of its repetition, of the run that derives the gradient or of a run next to a
//!    probe point; not a gradient, a learning rate or the new values of an optimizer step.
//!    ([`CheckError::NotFinite`])
//! 3. **Repeatable.** Every run at the same point with the same seed gives the same bits,
//!    whatever ran before: a fresh instance and its repetition, the run that derives, and
//!    one instance called at every probe point of every length in turn, three times over,
//!    for training (its outputs and its derived gradient) and for evaluation. A loss and a
//!    metric find what they kept with [`Ops::set_state`] at the earlier of these calls, as in
//!    a run. A result that depends on a counter, on earlier calls or on randomness outside
//!    [`Ops::random`] breaks it. ([`CheckError::NotDeterministic`])
//! 4. **Unchanged inputs.** After every run, the run that derives included, every input
//!    and trainable tensor reads the values it was given. ([`CheckError::InputChanged`])
//! 5. **Gradient.** At every probe point the gradient is checked at, every entry of the
//!    Jacobian the block derives agrees with the slope its values show, within the
//!    tolerance below; see *The guarantee of the gradient part*. Where no slope can be
//!    measured, the point is replaced; without enough measured points the block is
//!    refused. ([`CheckError::Gradient`], [`CheckError::Unmeasurable`]) This rule needs an
//!    [`Ops`] that can derive; with one that cannot, the report says that the gradient was
//!    not checked, and [`CheckReport::is_acceptance`] is false.
//! 6. **Every probe, at telling places and lengths.** Every probe point is held to every
//!    rule, not only the first. The points lie at random in the ranges of the example, near
//!    the edges of the ranges, and close to 0 (or to the end of the range nearest to it); at
//!    those special places every input keeps to a narrow band of its own, apart from the
//!    others and from 0, so that a kink where two inputs are equal or where one is 0 lies
//!    outside the step of a difference, which is shorter there. Where the gradient cannot
//!    be measured at a special place, further points of the same place are drawn; if none
//!    is measurable, the report names the place as not measured. Every named length
//!    of the example is probed at its value and, one at a time, at 1, at one more than its
//!    value, and at a length drawn from the seed between two more and twice its value plus
//!    two; a block that refuses a length with an error of its own, as one whose parameters
//!    fix it, is not held to that length.
//! 7. **Reference.** A loss, a metric and a schedule state a reference: an independent
//!    computation of the number they claim (`reference` of [`Loss`](crate::Loss),
//!    [`Metric`](crate::Metric), [`Schedule`](crate::Schedule)). Every probe has to agree
//!    with it within the allowance the reference states. A layer may state one
//!    ([`Layer::reference`](crate::Layer::reference)); then its evaluated outputs are held
//!    to it, whole numbers as the exact numbers they are. ([`CheckError::Reference`],
//!    [`CheckError::NoReference`]) A reference may be the source of the block computed once
//!    more with more digits, as a script gives one whose author wrote none
//!    ([`Basis::Recomputed`](crate::Basis::Recomputed)): it shows that the block computes what
//!    its source says, not that the source is the right one. What the values of a block were
//!    held to is part of the report ([`ValueCheck`]).
//! 8. **Optimizer.** Every instance computes with operations of its own. At every step,
//!    every tensor whose gradient is not 0 changes, and at the first step every tensor
//!    moves downhill, against its gradient; a tensor on its own and two tensors at once
//!    are probed. The example needs a positive learning rate. ([`CheckError::Behaviour`])
//! 9. **Schedule.** The learning rate is finite and at least 0 at every step of every run
//!    of 1 to 64 steps, of the example, one step longer and twice as long and one more (in
//!    full up to 4096 steps), and at the first three, the middle, the last three and 64
//!    steps drawn from the seed of longer runs and of runs of 2^20, 2^40 and 2^53 steps.
//!    A schedule may refuse a length of run with an error of its own at its first step,
//!    as one whose warm-up is longer than the run; not the example and its variants, and
//!    a run it begins it has to serve to its last step. One instance asked about these
//!    runs in turn gives what fresh instances give. ([`CheckError::Behaviour`])
//! 10. **Same in training and evaluation.** A layer whose training run draws no random
//!     numbers and neither reads nor keeps a state computes in training the same bits it
//!     computes in evaluation, at every probe point: what is trained is what is evaluated,
//!     and a reference holds both. ([`CheckError::Behaviour`])
//!
//! # The guarantee of the gradient part
//!
//! The block maps the components `x_i` of its floating point inputs and trainable tensors
//! to the elements `f_j` of its floating point outputs. At a probe point the check derives
//! every row `g_j.` of the Jacobian (every output element on its own, up to 64 of them)
//! and measures every column by moving `x_i` on its own (every component, up to 256 of
//! them). For the entry `(j, i)` it measures central differences with the steps `h` and
//! `h/2` and their uncertainty `U = 2 q2 + q1 + |D1 - D2|`: the rounding of the outputs to
//! `f32` over each difference (`q`), measured at the value of each output, and the part a
//! curve or rounding inside the block leaves between the two steps. With `r` the relative
//! tolerance of the settings (2 % by default) and `R_jv` the largest entry of row `j` that
//! the block derives for the same input or trainable tensor, the tolerance of the entry is
//!
//! ```text
//! tol_ji = r * (max(|g_ji|, |D2|) + R_jv / 256) + 4 * 2^-24 * R_jv
//! ```
//!
//! The last term is the rounding a derivative computed in `f32` carries itself.
//!
//! An entry agrees only where `|g_ji - D2| + U <= tol_ji`, so only where the derived entry
//! lies within `tol_ji` of the slope of the block's values, or where it is derived as 0 (to
//! within `4 * 2^-24` of the largest entry of its row, the rounding a derivative keeps
//! where the block does not depend on the component) and the values do not move up to the
//! longest step that measures cleanly. A point counts only where every entry agrees. An
//! entry is called wrong only where it lies beyond the
//! tolerance by more than `U` and the difference of the one-sided slopes, at two lengths
//! of the step, around three nearby centers as well, where the entry the block derives at
//! those centers keeps its distance from the slope measured there, where rounding inside
//! the block could not throw the output so far, and where every slope measured for it at
//! every length agrees with every other within their uncertainties. How far that rounding
//! throws an output is measured at the point, over several components. An entry once
//! measured as wrong never agrees as flat or as a small entry later. Hence:
//!
//! - **No wrong entry is accepted at a measured point.** A block whose derived entry at a
//!   probe point is off from the slope of its values by more than `tol_ji` — a factor of
//!   `1 + 2 %` or more on an entry that is not small in its row, a missing, zeroed or
//!   turned entry, a missing component of an input or a trainable tensor — is refused,
//!   with [`CheckError::Gradient`] where the measurement shows it at two lengths of the
//!   step, or with [`CheckError::Unmeasurable`] where the point stays open. This holds for
//!   any offset or size of the outputs: the rounding is measured at each output, never as
//!   a share of all of them, and an offset widens only `U`, which makes the step longer,
//!   never the tolerance.
//! - **What is measured.** Every entry of every component, at three random points, at
//!   one point near the edges and one near 0, and at one random point and one special
//!   point of every further length (rule 6). Beyond 64 output elements the rows are 64
//!   random groups of them, each element in exactly one group and weighted 0.5 to 1 in
//!   size with a random sign; beyond 256 components, 256 drawn at random per point, so a
//!   fault in one component is measured at a point with a chance of 256 / n. A special
//!   place at which no point can be measured is named in the report
//!   ([`Coverage::unmeasured_places`]), not refused; a wrong entry found there refuses.
//! - **A right block passes** where its values are smooth within the steps the check
//!   takes and its derivative is the one of its values to within `r`: then `U` falls
//!   below the tolerance at some step between 4^-5 and 4^5 times the step of the
//!   settings. Kinks within the step make a point open; it is replaced.
//!
//! The guarantee has limits, named here so that no one relies on more:
//!
//! - It covers the probe points. A fault that lies only in a region no probe point falls
//!   in, or only at a length of a named axis that is not probed, is not seen. The probe
//!   points follow from the seed; [`CheckSettings::with_fresh_seed`] draws one that a
//!   block cannot foresee, and the report names it, so that a finding can be repeated.
//! - It covers the slope at the scale of the steps: a fault that a block keeps within a
//!   range shorter than the shortest step around the point is not seen.
//! - An entry smaller than 1/256 of the largest entry of its row for the same input or
//!   trainable tensor is held to `r / 256` of that largest entry rather than to its own
//!   size. Entries of different variables are not held to each other's size, neither in
//!   that share nor in the rounding of the derivative: the slope of an input scaled to
//!   10^-6 is held to its own size next to a bias of 1. An entry that no step measures to its tolerance, and
//!   that no step measures as wrong, agrees within `r / 256` of the largest entry of its
//!   whole row: a slope of a tiny input next to a bias of 1 is not held to more than the
//!   output can show.
//! - A block whose values carry its inputs only to a few bits, as one that adds 10^6 to
//!   inputs between -1 and 1, is flat at the probe distance and moves in stairs beyond
//!   it. Its derivative is not shown by its values; the check refuses it, as not
//!   measurable or, where the values stay flat at every step, as wrong. It does not
//!   accept it.
//! - A slope too small to move the output by a single bit of `f32` at the longest step is
//!   not seen: where the block derives exactly 0 there, the entry agrees as long as that
//!   slope is below `r` per unit of the component or below `r` times the largest entry at
//!   the point. `1e-6 x + 1000` with its derivative left out is such a case: next to 1000
//!   the step of `f32` is `2^-14`, and the slope moves the output by less than that.
//! - An entry that looks wrong at one step length only is a suspect, not a finding; the
//!   block is refused when suspects show at two points, or the point stays open.
//! - `U` rests on the rounding of the outputs and on what two steps show of the rounding
//!   inside the block, which can act alike on both by chance. So a wrong entry has to stand
//!   out from that rounding: a fault that moves its output, at every step the check takes,
//!   by less than four times what rounding inside the block throws it by, is not called
//!   wrong. Its entry is held to `r / 256` of the largest entry of its whole row instead,
//!   or the point stays open.
//! - A block that recognizes the probe and computes otherwise elsewhere is not caught by
//!   any check that runs it.
//! - The values are checked only against a reference the block states (rule 7). A block
//!   without one is only consistent: its derivative fits its values, its values may still
//!   be wrong. A block held to its own source computed again may still have the wrong
//!   source. The report says which ([`ValueCheck`]).

mod case;
mod function;
mod gradient;
mod kinds;
mod observed;
mod point;
mod probe;

pub use case::{CheckCase, ExampleInput};

use crate::{Basis, Block, BlockError, BlockKind, Ops, OpsError, SourceFault, UseError};
use easylabs_ir::BlockId;
use probe::Probe;

/// Makes a fresh [`Ops`] whose random numbers are seeded with the given seed.
///
/// The check calls it many times. Two results for the same seed have to behave the same;
/// state kept in one must not show up in another.
pub type MakeOps<'a> = dyn FnMut(u64) -> Result<Box<dyn Ops>, OpsError> + 'a;

/// How strict and how thorough the acceptance check is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CheckSettings {
    /// The seed of the probe points. A fixed seed repeats a check exactly;
    /// [`CheckSettings::with_fresh_seed`] draws one that a block cannot foresee.
    pub seed: u64,
    /// The number of random points the block is probed at, at least 1. The gradient has to
    /// agree at this many points; up to four times as many are drawn to find them.
    pub points: usize,
    /// How far a component is moved to either side of the point for the first central
    /// difference, as a share of half the width of its range (at most 1). The check
    /// lengthens and shortens the step from there, by factors of 4 up to 4^5 each way.
    pub difference: f32,
    /// How far a derived entry of the Jacobian may lie from the slope of the values, as a
    /// share of the larger of the two, and as a share of 1/256 of the largest derived
    /// entry of its row (see the module documentation).
    pub relative_tolerance: f32,
    /// Rounding inside a block beyond the rounding of its outputs, per run, as a share of
    /// the size of each output: it widens the uncertainty of every measurement and so
    /// makes the check take longer steps; it never widens the tolerance. 0 by default: the
    /// rounding of every output is measured at its value, and rounding inside the block
    /// shows between two lengths of the step.
    pub absolute_tolerance: f32,
}

impl Default for CheckSettings {
    /// The seed 0, three points, a first step of 0.01, a relative tolerance of 2 % and no
    /// rounding beyond the measured one.
    fn default() -> Self {
        Self {
            seed: 0,
            points: 3,
            difference: 1e-2,
            relative_tolerance: 2e-2,
            absolute_tolerance: 0.0,
        }
    }
}

impl CheckSettings {
    /// The default settings with a seed drawn afresh, from the clock and from the random
    /// keys of this process: a block cannot foresee the probe points. The report names
    /// the seed ([`CheckReport::seed`]); a check that refused a block is repeated with
    /// these settings.
    pub fn with_fresh_seed() -> Self {
        use std::hash::{BuildHasher, Hasher};
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        if let Ok(since) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            hasher.write_u128(since.as_nanos());
        }
        hasher.write_u32(std::process::id());
        Self {
            seed: hasher.finish(),
            ..Self::default()
        }
    }
}

/// What became of the gradient part of the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GradientCheck {
    /// The derived gradients agreed with the central differences at this many random
    /// points, and at the special places.
    Passed {
        /// The number of points.
        points: usize,
    },
    /// Nothing is derived from this block: its kind has no gradient, or it has no
    /// floating point input, trainable tensor or output.
    NotApplicable,
    /// The [`Ops`] the check was run with cannot derive, so the gradient is unchecked.
    NotRun {
        /// What the [`Ops`] answered.
        reason: String,
    },
}

/// What the values of a block were held to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueCheck {
    /// Every output at every probe point agreed with the independent reference the block
    /// states: the block computes what it claims.
    Reference,
    /// Every output at every probe point agreed with the source of the block computed once
    /// more with more digits ([`Basis::Recomputed`](crate::Basis::Recomputed)), as for a formula
    /// and a script that states no reference of its own: the block computes what its source says,
    /// and no digit the result needs is lost on the way. Whether the source says what its
    /// author means is not shown, for example whether a sign is the right one; a library
    /// has to show this apart from [`ValueCheck::Reference`].
    Recomputed,
    /// The block states no reference. Its values are only held to being consistent: shape,
    /// finiteness, determinism and, where derived, a gradient that fits them. A block that
    /// computes the wrong function consistently passes; a library has to show this
    /// apart from [`ValueCheck::Reference`].
    ConsistentOnly,
}

impl ValueCheck {
    /// What agreeing with values of this basis shows.
    fn of(basis: Basis) -> Self {
        match basis {
            Basis::Independent => Self::Reference,
            Basis::Recomputed => Self::Recomputed,
        }
    }

    /// The one of the two that shows less: a block is shown as what its weakest probe shows.
    fn weaker(self, other: Self) -> Self {
        match (self, other) {
            (Self::ConsistentOnly, _) | (_, Self::ConsistentOnly) => Self::ConsistentOnly,
            (Self::Recomputed, _) | (_, Self::Recomputed) => Self::Recomputed,
            (Self::Reference, Self::Reference) => Self::Reference,
        }
    }
}

/// How much the check covered, for the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Coverage {
    /// The probe points at which every entry of the gradient that was measured agreed.
    pub gradient_points: usize,
    /// The probe points at which no slope could be measured; each was replaced.
    pub replaced_points: usize,
    /// The special places (near the edges, near 0) at which no point of the ones drawn
    /// could be measured: the gradient is not shown to be right there. A wrong entry found
    /// there refuses the block; an open one only shows here.
    pub unmeasured_places: usize,
    /// The components measured one by one, summed over the points of `gradient_points`.
    pub components_measured: usize,
    /// The components there were, summed over the same points; equal to
    /// `components_measured` when every component was measured.
    pub components_total: usize,
    /// Whether, at some point, the outputs were too many to be derived one by one and were
    /// derived in random groups.
    pub outputs_folded: bool,
    /// How often one instance of the block was called in turn, after it ran at every
    /// point (rule 3).
    pub calls_of_one_instance: usize,
}

impl Coverage {
    fn add(&mut self, other: &Self) {
        self.gradient_points += other.gradient_points;
        self.replaced_points += other.replaced_points;
        self.unmeasured_places += other.unmeasured_places;
        self.components_measured += other.components_measured;
        self.components_total += other.components_total;
        self.outputs_folded |= other.outputs_folded;
        self.calls_of_one_instance += other.calls_of_one_instance;
    }
}

/// The result of a check that found no fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    /// The block that was checked.
    pub block: BlockId,
    /// The kind of the block.
    pub kind: BlockKind,
    /// What became of the gradient part. Shape, finiteness and determinism passed.
    pub gradient: GradientCheck,
    /// What the values were held to: an independent reference, the source of the block
    /// computed again, or only consistency.
    pub values: ValueCheck,
    /// The seed of the probe points: the check repeats exactly with it.
    pub seed: u64,
    /// How much the check covered.
    pub coverage: Coverage,
}

impl CheckReport {
    /// Whether the block may be accepted on this report: every part of the check that
    /// applies to it was run. A report whose gradient was [`GradientCheck::NotRun`] found no
    /// fault, but leaves the derivatives of the block unchecked, so it is no acceptance.
    ///
    /// The check covers the example of the block. A recipe with other parameters, shapes
    /// or a longer schedule is not covered by it.
    pub fn is_acceptance(&self) -> bool {
        !matches!(self.gradient, GradientCheck::NotRun { .. })
    }

    /// Whether the block is accepted and its values were held to an independent
    /// reference: it is shown as right, not only as consistent.
    pub fn is_verified(&self) -> bool {
        self.is_acceptance() && self.values == ValueCheck::Reference
    }
}

/// Why a block failed its acceptance check. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CheckError {
    /// The settings make the check meaningless.
    #[error("the settings of the check are not usable: {reason}")]
    Settings {
        /// What is wrong.
        reason: String,
    },
    /// The example of the block cannot be run.
    #[error("the example of the block \"{block}\" cannot be run: {reason}")]
    Example {
        /// The block.
        block: BlockId,
        /// What is missing or wrong.
        reason: String,
    },
    /// The block cannot be built with the parameters of its example. The code is the code
    /// of the [`UseError`].
    #[error(transparent)]
    Use(#[from] UseError),
    /// The block returned something else than its shape check announced.
    #[error("the block \"{block}\" fails the shape check: {reason}")]
    Shape {
        /// The block.
        block: BlockId,
        /// What was announced and what was returned.
        reason: String,
    },
    /// A result is infinite or not a number.
    #[error("the block \"{block}\" gives a value that is not finite: {what}")]
    NotFinite {
        /// The block.
        block: BlockId,
        /// The result that holds the value.
        what: String,
    },
    /// Two runs with the same seed gave different results.
    #[error(
        "the block \"{block}\" is not deterministic: {what} differs between two runs with the same seed"
    )]
    NotDeterministic {
        /// The block.
        block: BlockId,
        /// The result that differs.
        what: String,
    },
    /// A derived entry of the Jacobian does not agree with the slope of the block's values.
    #[error(
        "the gradient of the block \"{block}\" is wrong for {variable}, {entry}: at a probe \
         point the derived slope is {derived}, the measured slope is {measured}"
    )]
    Gradient {
        /// The block.
        block: BlockId,
        /// The input or trainable tensor the gradient belongs to.
        variable: String,
        /// The entry of the Jacobian: the element of the tensor and the output it is
        /// derived for.
        entry: String,
        /// The slope the derived gradient gives.
        derived: f32,
        /// The slope central differences measure.
        measured: f32,
    },
    /// The slope of the block could not be measured at enough random probe points: wherever
    /// the check looked, the value bends
    /// within every step it took, as a staircase does, or changes too little against the
    /// rounding of its outputs, as next to a large constant, for the measurement to tell
    /// a right entry from a wrong one. A sound block with a few kinks does not end here,
    /// because the check replaces a point next to a kink by another one.
    #[error(
        "the gradient of the block \"{block}\" cannot be checked for {variable}: at each of \
         {points} probe points the value bends within every step or changes too little to \
         stand out from its rounding (first step {difference}), so no slope can be measured \
         there"
    )]
    Unmeasurable {
        /// The block.
        block: BlockId,
        /// The input or trainable tensor the slope was last measured for.
        variable: String,
        /// The number of probe points that were drawn.
        points: usize,
        /// The distance of the two points of a difference.
        difference: f32,
    },
    /// The block reported an error while its example ran.
    #[error("the block \"{block}\" failed while its example ran: {source}")]
    Block {
        /// The block.
        block: BlockId,
        /// What the block reported.
        source: BlockError,
    },
    /// The [`Ops`] the check was run with refused an operation of the check itself.
    #[error("the check of the block \"{block}\" could not be carried out: {source}")]
    Ops {
        /// The block.
        block: BlockId,
        /// What the [`Ops`] reported.
        source: OpsError,
    },
    /// The block disagrees with its reference, or its reference refused the probe: a
    /// reference that computes the source of the block again refuses where rounding or the
    /// range of `f32` decides the result.
    #[error("the block \"{block}\" does not give what its reference gives: {reason}")]
    Reference {
        /// The block.
        block: BlockId,
        /// Where they disagree, with both values, or why the reference refused.
        reason: String,
    },
    /// The block is a loss, metric or schedule and states no reference.
    #[error(
        "the block \"{block}\" is a {kind} and states no reference, an independent computation \
         of the number it claims; without one the check cannot tell a right {kind} from a wrong \
         one"
    )]
    NoReference {
        /// The block.
        block: BlockId,
        /// The kind of the block.
        kind: BlockKind,
    },
    /// The block does not behave as its kind requires: an optimizer that leaves a tensor
    /// with a gradient where it is or moves it uphill, a schedule with a negative rate.
    #[error("the block \"{block}\" does not behave as a {kind} has to: {reason}")]
    Behaviour {
        /// The block.
        block: BlockId,
        /// The kind of the block.
        kind: BlockKind,
        /// What it did.
        reason: String,
    },
    /// An input or trainable tensor holds other values after the block ran.
    #[error("the block \"{block}\" changed {what} it was given")]
    InputChanged {
        /// The block.
        block: BlockId,
        /// The tensor that changed.
        what: String,
    },
}

impl CheckError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Settings { .. } => "EL-API-301",
            Self::Example { .. } => "EL-API-302",
            Self::Use(error) => error.code(),
            Self::Shape { .. } => "EL-API-303",
            Self::NotFinite { .. } => "EL-API-304",
            Self::NotDeterministic { .. } => "EL-API-305",
            Self::Gradient { .. } => "EL-API-306",
            Self::Block { .. } => "EL-API-307",
            Self::Ops { .. } => "EL-API-308",
            Self::Unmeasurable { .. } => "EL-API-309",
            Self::Reference { .. } => "EL-API-310",
            Self::NoReference { .. } => "EL-API-311",
            Self::Behaviour { .. } => "EL-API-312",
            Self::InputChanged { .. } => "EL-API-313",
        }
    }

    /// The line and column in the source of the block the error belongs to, as far as the block
    /// names them.
    pub fn position(&self) -> (Option<u32>, Option<u32>) {
        match self {
            Self::Block {
                source: BlockError::Source { line, column, .. },
                ..
            }
            | Self::Use(UseError::Rejected {
                source: BlockError::Source { line, column, .. },
                ..
            }) => (*line, *column),
            _ => (None, None),
        }
    }

    /// The error as data for a user interface. Where the block names what is wrong in its
    /// source, that is the fault: it says more than that the check ended there.
    ///
    /// The values are those that read the same in every language. What the check describes in
    /// English, such as the result that is not finite, stays in the message.
    pub fn fault(&self) -> SourceFault {
        let fault = SourceFault::new(self.code());
        match self {
            Self::Block {
                source:
                    BlockError::Source {
                        fault: Some(found), ..
                    },
                ..
            }
            | Self::Use(UseError::Rejected {
                source:
                    BlockError::Source {
                        fault: Some(found), ..
                    },
                ..
            }) => (**found).clone(),
            Self::Settings { .. } => fault,
            Self::Use(UseError::WrongKind {
                block,
                expected,
                found,
            }) => fault
                .with("block", block)
                .with("expected", expected)
                .with("found", found),
            Self::Use(
                UseError::UnknownParam { block, param } | UseError::MissingParam { block, param },
            ) => fault.with("block", block).with("param", param),
            Self::Use(UseError::ParamType {
                block,
                param,
                expected,
                found,
            }) => fault
                .with("block", block)
                .with("param", param)
                .with("expected", expected)
                .with("found", found),
            Self::Use(UseError::UnknownBlock { block } | UseError::Rejected { block, .. })
            | Self::Example { block, .. }
            | Self::Shape { block, .. }
            | Self::NotFinite { block, .. }
            | Self::NotDeterministic { block, .. }
            | Self::Block { block, .. }
            | Self::Ops { block, .. }
            | Self::Reference { block, .. }
            | Self::InputChanged { block, .. } => fault.with("block", block),
            Self::Gradient {
                block,
                derived,
                measured,
                ..
            } => fault
                .with("block", block)
                .with("derived", derived)
                .with("measured", measured),
            Self::Unmeasurable {
                block,
                points,
                difference,
                ..
            } => fault
                .with("block", block)
                .with("points", points)
                .with("difference", difference),
            Self::NoReference { block, kind } | Self::Behaviour { block, kind, .. } => {
                fault.with("block", block).with("kind", kind)
            }
        }
    }
}

/// Runs the acceptance check of `block` on its example.
///
/// `make_ops` provides the tensor operations: with the reference implementation the check
/// covers shape, finiteness and determinism; with the operations of an engine it also
/// covers the gradient. The first fault ends the check.
///
/// Settings with no points, a difference that is not a positive number, or a tolerance
/// that is not a number of at least 0 are refused with [`CheckError::Settings`].
pub fn check_block(
    block: &Block,
    make_ops: &mut MakeOps<'_>,
    settings: &CheckSettings,
) -> Result<CheckReport, CheckError> {
    if settings.points == 0 {
        return Err(CheckError::Settings {
            reason: "the number of points is 0, at least 1 is needed".to_owned(),
        });
    }
    let usable = |value: f32| value.is_finite() && value > 0.0;
    if !usable(settings.difference) {
        return Err(CheckError::Settings {
            reason: format!(
                "the difference is {}, a positive number is needed",
                settings.difference
            ),
        });
    }
    // A tolerance that is infinite, not a number or negative would let every gradient
    // pass, or none; 0 asks for an exact match and is allowed.
    for (name, tolerance) in [
        ("relative tolerance", settings.relative_tolerance),
        ("absolute tolerance", settings.absolute_tolerance),
    ] {
        if !(tolerance.is_finite() && tolerance >= 0.0) {
            return Err(CheckError::Settings {
                reason: format!("the {name} is {tolerance}, a number of at least 0 is needed"),
            });
        }
    }
    let mut probe = Probe {
        block,
        make_ops,
        settings,
    };
    let found = kinds::check(&mut probe)?;
    Ok(CheckReport {
        block: block.spec.id.clone(),
        kind: block.spec.kind,
        gradient: found.gradient,
        values: found.values,
        seed: settings.seed,
        coverage: found.coverage,
    })
}
