//! The gradient part of the acceptance check: every entry of the Jacobian the block
//! derives, against the slope a central difference measures, with the uncertainty of
//! that measurement.
//!
//! # What is compared
//!
//! At a probe point the block maps the components of its inputs and trainable tensors
//! (`x_i`, every element of every floating point tensor) to the elements of its outputs
//! (`f_j`). Its derivative is the matrix `J_ji = d f_j / d x_i`.
//!
//! - **Derived.** Each output element `j` is derived on its own: the block is run with
//!   every variable watched and the gradient of `f_j` is taken. That gives row `j` of the
//!   Jacobian the block's derivative claims, `g_ji`. A block with more than [`MAX_ROWS`]
//!   output elements has its elements dealt at random into [`MAX_ROWS`] groups instead, each
//!   element in exactly one group, and each group is derived as one row, its elements
//!   weighted by a number between 0.5 and 1 in size with a random sign. A group sums the
//!   rounding of its own elements only, about n / 64 of them, not of every output.
//! - **Measured.** Each component `x_i` is moved on its own, by `±h` and `±h/2`, and the
//!   outputs are run there. From the four runs and the run at the point itself come, for
//!   every row at once, the central differences `D1` (step `h`) and `D2` (step `h/2`) and
//!   the one-sided slopes to either side. The distance moved is the one `f32` stored, not
//!   the one asked for. A block with more than [`MAX_COMPONENTS`] components is measured
//!   at that many components drawn at random from the seed of the point.
//!
//! # The uncertainty of a measurement
//!
//! `D2` differs from the slope of the block by its rounding and by the curve of the block
//! within the step:
//!
//! - every output read back is rounded to `f32`, by at most half the spacing of `f32` at
//!   its value; over the two runs of a difference that is `q2 = (e+ + e-) / a2`, with `e`
//!   the rounding of the run and `a2` the distance between the two points. `q1` is the
//!   same for the step `h`. The rounding is measured at the value of each output, so a
//!   large constant in an output widens it by exactly the spacing of `f32` there, no more;
//! - the curve adds `c h^2` to a central difference; between `h` and `h/2` that leaves
//!   `D1 - D2 = 3/4 c h^2` plus rounding, so `|D1 - D2|` bounds what the curve and any
//!   rounding inside the block, coarser than that of the outputs, do to `D2`.
//!
//! The uncertainty is `U = 2 q2 + q1 + |D1 - D2|`. It bounds `|D2 - J_ji|` where the block
//! is smooth over the step and computes its outputs to their rounding; rounding inside
//! the block shows up as a difference between `D1` and `D2`, unless it happens to act alike
//! on both.
//!
//! # Rounding inside the block
//!
//! A block can round its numbers inside more coarsely than its outputs show: where large
//! parts cancel, or in a sum over many shares. Where a small entry says that an output
//! moves a little, the output then stays where it is or moves by whole steps of that inner
//! rounding, and by chance it does so alike at two lengths of the step and around every
//! center. Such an entry looks wrong although it is right.
//!
//! How far rounding throws a row is seen in its values alone, whatever the slope in question
//! is. So it is measured on its own: the value of the row at the point is held to the cubic
//! through its values at four points close by, none further away than `2 * 4^-3` of the step
//! of the settings. Over so short a way a curve adds next to nothing and a kink a small share
//! of the way; what is left between the value and the cubic, beyond the rounding of the
//! outputs read back, is rounding inside the block. The largest of at least
//! [`SCATTER_SAMPLES`] such residues is the scatter `S` of the row at this point. They are
//! taken with the components whose entries in the row are the largest,
//! [`SCATTER_COMPONENTS`] of every variable, and with the component in question. A block
//! that rounds nothing but its outputs has the scatter 0.
//!
//! Before an entry refuses a block, every finding against it is held to the scatter: it
//! counts only where the output would have to be thrown by more than [`SCATTERS`] times `S`
//! over the step to explain it, so where the margin by which the entry lies beyond the
//! tolerance and the uncertainty, times the distance `a2` of the two points, is larger than
//! that. A finding that does not count leaves its reading open, with `SCATTERS S / a2` added
//! to the uncertainty. That part falls with the length of the step: a wrong entry stands out
//! at a longer step, and one of about the size of the other entries of its row at the step
//! of the settings already.
//!
//! # The verdict on one entry
//!
//! With `tol = r (max(|g|, |D2|) + s R_jv) + d R_jv`, where `r` is the relative tolerance
//! of the settings, `R_jv` the largest entry of row `j` that the block derives for the same
//! variable (the same input or trainable tensor), `s` = [`SMALL_ENTRY`] and `d` =
//! [`DERIVED_ROUNDING`], the rounding a derived entry carries:
//!
//! - **agrees** where `|g - D2| + U <= tol`: then `|g - J_ji| <= tol`;
//! - **is wrong** where, with `b` the difference of the one-sided slopes beyond their
//!   rounding, `|g - D2| - (U + b) > tol` and `|g - D1| - (U + b) > tol` and `b` is no
//!   more than half of `|g - D2|` (a kink within the step, whose one-sided slopes differ
//!   by about twice the error it causes, is not taken for a wrong gradient), and the same
//!   difference taken around three centers a fifth and two fifths of the step away moves
//!   by less than the margin of the finding, and so does the distance between the entry
//!   the block derives at those centers and the slope measured there (rounding inside the
//!   block, which two steps around one center may show alike by chance, moves the first;
//!   rounding of the derivative itself, or a bend narrower than the step, the second; a
//!   wrong derivative moves neither).
//!   A finding counts only where it shows at two lengths of the step, only where the
//!   scatter of the row does not explain it (see *Rounding inside the block*), and only
//!   where every slope measured for the entry, at every length tried, agrees with every
//!   other within both uncertainties: an entry whose measured slope moves between lengths
//!   beyond them follows no slope at those steps and is never called wrong;
//! - is **open** otherwise. Where rounding makes most of `U`, the step is lengthened, up
//!   to 4^5 times; where the curve or a kink does, it is shortened, down to 4^-5 times. A
//!   longer step that leaves the domain of the block, or a shorter one that `f32` cannot
//!   hold apart from the point, ends that direction.
//!
//! Where the derived entry is 0, to within `d R_j` with `R_j` the largest entry of the whole
//! row (the rounding a derivative keeps where the block does not depend on the component),
//! and the output of the row did not move by a single bit at any run of a step, the entry
//! is flat there. Rounding inside a block can hide a
//! slope over a short step, so a flat entry is measured at longer steps once no other
//! entry of the component needs a step: a slope measured there cleanly decides, as above;
//! the entry agrees where the longest step is flat as well, or where the longer steps only
//! show a kink or a curve. Where the derived entry is larger and nothing moved, the reading
//! is judged as any other: a slope of the size derived would have moved the output.
//!
//! A point agrees when every entry of every component measured agrees. One entry that is
//! wrong refuses the block. One entry that stays open makes the point one at which no
//! slope can be measured, never one at which the gradient agrees; the check replaces it.
//!
//! # What follows
//!
//! An entry is only ever counted as agreeing where `|g - D2| + U <= tol`, where it is
//! derived as 0 to within `d R_j` and the values did not move up to the longest step that
//! measures cleanly, or where no step could measure it to `tol`, none measured it as wrong
//! and one found it within the tolerance of a small entry of its whole row,
//! `r (max(|g|, |D2|) + s R_j)`, with `R_j` the largest entry of the row. Neither of the
//! last two holds for an entry that a step measured as wrong, beyond the scatter of its row.
//! So a block whose derived entry is off from the slope of its values by more than `tol` at
//! a point is never accepted at that point, whatever offset, size or scale its outputs
//! have: it is refused there as wrong, or the point stays open. The limits are those of
//! the measurement: `U` assumes the block is smooth within the step and that its rounding
//! inside shows between two steps; a fault that lies only between the probe points, or
//! only below the shortest step, is not seen; and a fault that moves its output by less than
//! [`SCATTERS`] times the scatter of the row, at every step, is held to the tolerance of a
//! small entry of its whole row only.

use super::{
    CheckError, GradientCheck,
    function::{Instance, Subject, check_announced, check_unchanged, run},
    point::{Point, Variable, upload},
    probe::{Probe, Read, block_failed, not_deterministic, not_finite, ops_failed},
};
use crate::{Generator, OpsError, Tensors};
use easylabs_ir::DType;
use std::collections::BTreeMap;

/// The most output elements that are derived one by one; beyond it the elements are dealt
/// at random into that many groups, each derived as one row.
pub(super) const MAX_ROWS: usize = 64;

/// The most components that are measured one by one at a point; beyond it that many are
/// drawn at random from the seed of the point.
pub(super) const MAX_COMPONENTS: usize = 256;

/// The share of the largest entry of a row, among the entries of one variable, below which
/// an entry is held to the tolerance of that share rather than to its own size: 1/256.
const SMALL_ENTRY: f64 = 1.0 / 256.0;

/// How many units of the rounding of `f32` (`2^-24`) of the largest entry of its row, among
/// the entries of the same variable, a derived entry may be off: the rounding a derivative
/// computed in `f32` carries, as where it is the difference of two large terms. Entries of
/// another variable, as of a tiny input next to a bias, say nothing about it.
const DERIVED_ROUNDING: f64 = 4.0 / 16_777_216.0;

/// The factor between two lengths of the step.
const FACTOR: f32 = 4.0;

/// How often the step may be lengthened and shortened by [`FACTOR`].
const WIDEST: i32 = 5;
const NARROWEST: i32 = -5;

/// How many lengths of the step have to show a wrong entry before the block is refused.
const CONFIRMATIONS: usize = 2;

/// How many times the scatter of its row an output would have to be thrown to explain a
/// finding, before the finding counts.
const SCATTERS: f64 = 4.0;

/// The step the scatter of a row is measured with, as the power of [`FACTOR`] times the step
/// of the settings. The rounding inside a block does not depend on the length of the step,
/// while what a curve adds falls with its fourth power: this one is short enough for a
/// function that grows by a factor of 20 over the step of the settings, and still far longer
/// than the spacing of `f32`.
const SCATTER_STEP: i32 = -3;

/// Where the four points lie that a residue is measured with, as shares of the step: on
/// both sides and uneven, so that equal roundings on both sides do not cancel.
const SCATTER_PLACES: [f32; 4] = [1.0, -0.7, 0.4, -0.25];

/// The most components of one variable the scatter of a row is measured with.
const SCATTER_COMPONENTS: usize = 4;

/// The fewest residues the scatter of a row is taken from. A row that depends on fewer
/// components is measured with several lengths of the step for each of them.
const SCATTER_SAMPLES: usize = 16;

/// What the gradient part found at one probe point.
pub(super) enum Slope {
    /// Every entry measured agrees.
    Agrees,
    /// An entry stayed open for this variable: no slope could be measured there. If an
    /// entry looked wrong at one length of the step, `suspect` says so: a fault that looks
    /// wrong at a further point too refuses the block.
    Bends {
        variable: String,
        suspect: Option<CheckError>,
    },
    /// The gradient part cannot be carried out at all.
    Unchecked(GradientCheck),
}

/// How much of the Jacobian the check of one point covered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Covered {
    /// The components measured one by one.
    pub components: usize,
    /// The components there are.
    pub of: usize,
    /// Whether every output element was derived on its own.
    pub every_output: bool,
}

/// One row of the Jacobian: a weight for every element of every floating point output.
struct Row {
    weights: BTreeMap<String, Vec<f32>>,
    /// The elements of every output that have a weight other than 0, each as its place and
    /// its weight. A row is folded after every run of the block, and a group holds only one
    /// in [`MAX_ROWS`] of the elements.
    elements: BTreeMap<String, Vec<(usize, f64)>>,
    /// The single output element the row stands for, if it is one.
    single: Option<(String, usize)>,
}

impl Row {
    fn new(weights: BTreeMap<String, Vec<f32>>, single: Option<(String, usize)>) -> Self {
        let elements = weights
            .iter()
            .map(|(name, weights)| {
                let own = weights
                    .iter()
                    .enumerate()
                    .filter(|(_, weight)| **weight != 0.0)
                    .map(|(place, weight)| (place, f64::from(*weight)))
                    .collect();
                (name.clone(), own)
            })
            .collect();
        Self {
            weights,
            elements,
            single,
        }
    }

    fn label(&self) -> String {
        match &self.single {
            Some((name, place)) => format!("the output \"{name}\", element {place}"),
            None => "a random group of the output elements".to_owned(),
        }
    }

    /// The row folded from `outputs`, and the rounding of that number: half the spacing
    /// of `f32` at every output, times its weight.
    fn fold(&self, outputs: &BTreeMap<String, Read>) -> (f64, f64) {
        if let Some((name, place)) = &self.single {
            let value = outputs
                .get(name)
                .and_then(|output| output.values.get(*place))
                .copied()
                .unwrap_or(0.0);
            return (f64::from(value), spacing(value) / 2.0);
        }
        let mut value = 0.0;
        let mut rounding = 0.0;
        for (name, elements) in &self.elements {
            let Some(output) = outputs.get(name) else {
                continue;
            };
            for (place, weight) in elements {
                let Some(found) = output.values.get(*place) else {
                    continue;
                };
                value += f64::from(*found) * weight;
                rounding += spacing(*found) / 2.0 * weight.abs();
            }
        }
        (value, rounding)
    }
}

/// The distance from `value` to the next `f32` away from 0.
fn spacing(value: f32) -> f64 {
    let size = value.abs();
    f64::from(size.next_up()) - f64::from(size)
}

/// The outputs that hold floating point numbers.
fn float_outputs(outputs: &BTreeMap<String, Read>) -> impl Iterator<Item = (&String, &Read)> {
    outputs
        .iter()
        .filter(|(_, output)| output.dtype == DType::F32)
}

/// The rows of a point: every output element on its own, or, where there are more than
/// [`MAX_ROWS`], that many random groups of them with random weights.
fn rows(outputs: &BTreeMap<String, Read>, seed: u64) -> Vec<Row> {
    let count: usize = float_outputs(outputs)
        .map(|(_, output)| output.values.len())
        .sum();
    let zeros = || -> BTreeMap<String, Vec<f32>> {
        float_outputs(outputs)
            .map(|(name, output)| (name.clone(), vec![0.0; output.values.len()]))
            .collect()
    };
    if count <= MAX_ROWS {
        let mut rows = Vec::with_capacity(count);
        for (name, output) in float_outputs(outputs) {
            for place in 0..output.values.len() {
                let mut weights = zeros();
                if let Some(weight) = weights.get_mut(name).and_then(|row| row.get_mut(place)) {
                    *weight = 1.0;
                }
                rows.push(Row::new(weights, Some((name.clone(), place))));
            }
        }
        return rows;
    }
    let mut elements: Vec<(String, usize)> = float_outputs(outputs)
        .flat_map(|(name, output)| (0..output.values.len()).map(move |place| (name.clone(), place)))
        .collect();
    let mut generator = Generator::for_name(seed, "rows");
    for last in (1..elements.len()).rev() {
        let other = usize::try_from(generator.next_u64() % (last as u64 + 1)).unwrap_or(last);
        elements.swap(last, other);
    }
    let mut groups: Vec<BTreeMap<String, Vec<f32>>> = (0..MAX_ROWS).map(|_| zeros()).collect();
    for (index, (name, place)) in elements.into_iter().enumerate() {
        let size = generator.uniform(0.5, 1.0);
        let weight = if generator.next_u64() & 1 == 0 {
            size
        } else {
            -size
        };
        if let Some(slot) = groups[index % MAX_ROWS]
            .get_mut(&name)
            .and_then(|weights| weights.get_mut(place))
        {
            *slot = weight;
        }
    }
    groups
        .into_iter()
        .map(|weights| Row::new(weights, None))
        .collect()
}

/// A weight for every element of every floating point output, between 0.5 and 1 in size
/// with a random sign: a fold in which no element can be lost to a small weight.
pub(super) fn random_fold(
    outputs: &BTreeMap<String, Read>,
    seed: u64,
    name: &str,
) -> BTreeMap<String, Vec<f32>> {
    float_outputs(outputs)
        .map(|(output, read)| {
            let mut generator = Generator::for_name(seed, &format!("{name}/{output}"));
            let weights = (0..read.values.len())
                .map(|_| {
                    let size = generator.uniform(0.5, 1.0);
                    if generator.next_u64() & 1 == 0 {
                        size
                    } else {
                        -size
                    }
                })
                .collect();
            (output.clone(), weights)
        })
        .collect()
}

/// How far apart the largest and the smallest of `values` lie.
fn range(values: &[f64]) -> f64 {
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    high - low
}

/// The components measured at a point: every element of every variable, or
/// [`MAX_COMPONENTS`] of them drawn at random where there are more.
fn components(counts: &[usize], seed: u64) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize)> = counts
        .iter()
        .enumerate()
        .flat_map(|(variable, count)| (0..*count).map(move |element| (variable, element)))
        .collect();
    if all.len() > MAX_COMPONENTS {
        let mut generator = Generator::for_name(seed, "components");
        for place in 0..MAX_COMPONENTS {
            let rest = (all.len() - place) as u64;
            let other = place + (generator.next_u64() % rest) as usize;
            all.swap(place, other);
        }
        all.truncate(MAX_COMPONENTS);
        all.sort_unstable();
    }
    all
}

/// Compares, at one probe point, every entry of the Jacobian the block derives with the
/// slope a central difference measures (see the documentation of this module).
pub(super) fn check_gradient(
    probe: &mut Probe<'_, '_>,
    subject: &Subject<'_>,
    point: &Point,
    outputs: &BTreeMap<String, Read>,
    seed: u64,
) -> Result<(Slope, Covered), CheckError> {
    let block = probe.block;
    let refused = |source| ops_failed(block, source);
    let variables = point.variables();
    let mut covered = Covered::default();
    if variables.is_empty() || float_outputs(outputs).all(|(_, output)| output.values.is_empty()) {
        return Ok((Slope::Unchecked(GradientCheck::NotApplicable), covered));
    }
    let rows = rows(outputs, seed);
    covered.every_output = rows.iter().all(|row| row.single.is_some());
    let mut derived: Vec<Vec<Vec<f32>>> = Vec::with_capacity(rows.len());
    for row in &rows {
        match derive(
            probe,
            subject,
            point,
            outputs,
            &variables,
            seed,
            &row.weights,
            None,
        )? {
            Ok(gradients) => derived.push(gradients),
            Err(unchecked) => return Ok((Slope::Unchecked(unchecked), covered)),
        }
    }
    // The largest derived entry of every row, for every variable on its own: an input and
    // a trainable tensor can have entries of very different sizes in the same row, and a
    // small entry of one is not held to the size of the other.
    let largest: Vec<Vec<f64>> = derived
        .iter()
        .map(|gradients| {
            gradients
                .iter()
                .map(|variable| {
                    variable.iter().fold(0.0, |largest: f64, slope| {
                        largest.max(f64::from(slope.abs()))
                    })
                })
                .collect()
        })
        .collect();
    let of_row: Vec<f64> = largest
        .iter()
        .map(|row| row.iter().fold(0.0, |most: f64, entry| most.max(*entry)))
        .collect();
    let overall = largest
        .iter()
        .flatten()
        .fold(0.0, |most: f64, entry| most.max(*entry));
    let mut counts = Vec::with_capacity(variables.len());
    for variable in &variables {
        counts.push(point.values(variable).map_err(refused)?.len());
    }
    let chosen = components(&counts, seed);
    covered.of = counts.iter().sum();
    covered.components = chosen.len();
    let relative = f64::from(probe.settings.relative_tolerance);
    let mut scatter = Scatter {
        point,
        variables: &variables,
        chosen: &chosen,
        rows: &rows,
        derived: &derived,
        center: outputs,
        seed,
        known: BTreeMap::new(),
    };
    for &(index, element) in &chosen {
        let variable = &variables[index];
        let gradients: Vec<f64> = derived
            .iter()
            .map(|gradients| f64::from(gradients[index][element]))
            .collect();
        let base = probe.settings.difference * variable.step_scale;
        let at = f64::from(point.values(variable).map_err(refused)?[element]);
        let mut component = Component {
            point,
            variable,
            index,
            element,
            at,
            base,
            rows: &rows,
            gradients,
            largest: largest.iter().map(|row| row[index]).collect(),
            largest_of_row: of_row.clone(),
            overall,
            relative,
            center: outputs,
            seed,
            runs: BTreeMap::new(),
        };
        match component.verdict(probe, subject, &mut scatter)? {
            Verdict::Agrees => {}
            Verdict::Open { suspect } => {
                let label = format!("{}, element {element}", variable.label());
                let suspect = suspect.map(|(row, derived, measured)| CheckError::Gradient {
                    block: block.spec.id.clone(),
                    variable: variable.label(),
                    entry: format!("element {element}, against {}", rows[row].label()),
                    derived: derived as f32,
                    measured: measured as f32,
                });
                return Ok((
                    Slope::Bends {
                        variable: label,
                        suspect,
                    },
                    covered,
                ));
            }
            Verdict::Wrong {
                row,
                derived,
                measured,
            } => {
                return Err(CheckError::Gradient {
                    block: block.spec.id.clone(),
                    variable: variable.label(),
                    entry: format!("element {element}, against {}", rows[row].label()),
                    derived: derived as f32,
                    measured: measured as f32,
                });
            }
        }
    }
    Ok((Slope::Agrees, covered))
}

/// What the measurements of one component say.
enum Verdict {
    /// Every entry agrees.
    Agrees,
    /// An entry stayed open; `suspect` is an entry that looked wrong at one length of the
    /// step: its row, derived and measured slope.
    Open { suspect: Option<(usize, f64, f64)> },
    /// The entry of `row` is wrong: derived and measured slope.
    Wrong {
        row: usize,
        derived: f64,
        measured: f64,
    },
}

/// What one length of the step says about one entry.
enum Reading {
    Agrees,
    /// Nothing moved and nothing is derived; agrees only at the longest step that can be
    /// taken, where a slope the block hides inside would show if it had one. The slope
    /// measured is 0, to within `uncertainty`.
    Silent {
        uncertainty: f64,
    },
    /// The derived entry lies outside the tolerance of the slope `measured`, which is known
    /// to within `uncertainty`.
    Wrong {
        measured: f64,
        uncertainty: f64,
        /// How far the entry lies beyond the tolerance `tol`, after the uncertainty.
        margin: f64,
        tol: f64,
        /// The distance between the two points `measured` is taken from.
        apart: f64,
        /// How much more uncertainty would still leave the entry within the tolerance it
        /// would have as a small entry of its whole row; below 0 where it lies outside.
        slack: f64,
    },
    /// Open; `noise` is the part of the uncertainty that rounding makes, `spread` the part
    /// that the curve or a kink makes. The slope `measured` is known to within
    /// `uncertainty`.
    Open {
        noise: f64,
        spread: f64,
        tol: f64,
        measured: f64,
        uncertainty: f64,
        /// Whether the entry lies within the tolerance it would have as a small entry of
        /// its whole row; see [`Component::largest_of_row`].
        loose: bool,
    },
}

impl Reading {
    /// The slope this reading measured, and to within what; none where it agrees.
    fn slope(&self) -> Option<(f64, f64)> {
        match self {
            Reading::Agrees => None,
            Reading::Silent { uncertainty } => Some((0.0, *uncertainty)),
            Reading::Wrong {
                measured,
                uncertainty,
                ..
            }
            | Reading::Open {
                measured,
                uncertainty,
                ..
            } => Some((*measured, *uncertainty)),
        }
    }
}

/// An entry that looked wrong at one length of the step.
struct Finding {
    /// The slope measured there.
    measured: f64,
    /// How far rounding would have to throw the output over the step to explain it.
    excess: f64,
    /// The distance between the two points of the step.
    apart: f64,
    /// As in [`Reading::Wrong`].
    slack: f64,
}

/// What one length of the step gave.
enum Step {
    /// `f32` cannot hold the moved points apart: the step is too short.
    TooShort,
    /// A lengthened step left the domain of the block.
    TooLong,
    /// A reading for every row.
    Readings(Vec<Reading>),
}

/// The runs of the block at one moved point: where the component lies, and the outputs.
type Run = Option<(f64, BTreeMap<String, Read>)>;

/// One component of a probe point, with the entries derived for it.
struct Component<'p> {
    point: &'p Point,
    variable: &'p Variable,
    /// Which of the variables of the point it belongs to.
    index: usize,
    element: usize,
    /// Where the component lies at the point.
    at: f64,
    /// The step of the settings, for this variable and place.
    base: f32,
    rows: &'p [Row],
    /// The derived entry of every row for this component.
    gradients: Vec<f64>,
    /// The largest derived entry of every row, among the entries of this variable.
    largest: Vec<f64>,
    /// The largest derived entry of every row, among all entries. An entry that no step
    /// can measure to the tolerance of its own variable, and that no step measured as
    /// wrong, agrees where it lies within the tolerance of a small entry of its whole row:
    /// an entry far below the size of the row, as the slope of a tiny input next to a
    /// bias, is not held to more than the outputs can show.
    largest_of_row: Vec<f64>,
    /// The largest derived entry of the point.
    overall: f64,
    relative: f64,
    center: &'p BTreeMap<String, Read>,
    seed: u64,
    /// The runs taken so far, by the bits of the amount moved.
    runs: BTreeMap<u32, Run>,
}

impl Component<'_> {
    /// Measures the component with the step of the settings and, as long as an entry is
    /// open, with longer or shorter steps: longer where rounding makes most of the
    /// uncertainty, shorter where the curve or a kink does. A step that cannot be taken
    /// bounds the steps on its side.
    fn verdict(
        &mut self,
        probe: &mut Probe<'_, '_>,
        subject: &Subject<'_>,
        scatter: &mut Scatter<'_>,
    ) -> Result<Verdict, CheckError> {
        let count = self.rows.len();
        let mut agreed = vec![false; count];
        // Every slope measured for a row with its uncertainty, and the rows whose slope
        // moved between lengths beyond the uncertainties.
        let mut seen: Vec<Vec<(f64, f64)>> = vec![Vec::new(); count];
        let mut unsteady = vec![false; count];
        // What was found against a row, as far as the scatter of the row does not explain
        // it. The scatter is measured only once a row would refuse the block, or once no
        // step is left: until then every finding stands.
        let mut findings: Vec<Vec<Finding>> = (0..count).map(|_| Vec::new()).collect();
        // The rows that were flat, with nothing derived, at some step; the rows that lay
        // within the tolerance of a small entry of their whole row at some step.
        let mut flat = vec![false; count];
        let mut loose = vec![false; count];
        // The lengths tried, and the bounds beyond which no step can be taken.
        let mut tried = std::collections::BTreeSet::new();
        let (mut longest_possible, mut shortest_possible) = (WIDEST, NARROWEST);
        let mut exponent = 0i32;
        loop {
            let mut wider = 0usize;
            let mut narrower = 0usize;
            let mut jump = 1i32;
            let mut confirming = false;
            match self.step(probe, subject, exponent)? {
                Step::TooShort => {
                    if exponent <= 0 {
                        shortest_possible = exponent + 1;
                    }
                    wider += 1;
                }
                Step::TooLong => {
                    if exponent >= 0 {
                        longest_possible = exponent - 1;
                    }
                    narrower += 1;
                }
                Step::Readings(mut readings) => {
                    for row in self.steady(probe, subject, exponent, &agreed, &mut readings)? {
                        // A slope that moves between centers close by says nothing about
                        // whether the row is flat.
                        flat[row] = false;
                    }
                    for (row, reading) in readings.into_iter().enumerate() {
                        if agreed[row] {
                            continue;
                        }
                        // Every slope measured for the row, at every length, has to agree
                        // with every other within both uncertainties; a row whose slope
                        // moves beyond them between lengths does not follow one slope at
                        // these steps, and is never called wrong.
                        if let Some((measured, uncertainty)) = reading.slope() {
                            let steady = seen[row].iter().all(|(other, other_uncertainty)| {
                                (measured - other).abs() <= uncertainty + other_uncertainty
                            });
                            unsteady[row] |= !steady;
                            seen[row].push((measured, uncertainty));
                        }
                        match reading {
                            Reading::Agrees => agreed[row] = true,
                            Reading::Silent { .. } if exponent >= longest_possible => {
                                agreed[row] = true;
                            }
                            // A slope the block rounds away inside could still show at a
                            // longer step: one that is measured there cleanly decides.
                            Reading::Silent { .. } => {
                                // It waits: the step only lengthens for it once no
                                // other row needs a step. A row measured as wrong at
                                // another length is not made flat by a step too short
                                // to show it.
                                flat[row] = findings[row].is_empty();
                            }
                            Reading::Wrong {
                                measured,
                                margin,
                                apart,
                                slack,
                                ..
                            } => {
                                flat[row] = false;
                                findings[row].push(Finding {
                                    measured,
                                    excess: margin * apart,
                                    apart,
                                    slack,
                                });
                                if !unsteady[row] && findings[row].len() >= CONFIRMATIONS {
                                    let place = (self.index, self.element);
                                    let thrown = scatter.of(probe, subject, row, place)?;
                                    loose[row] |= sift(&mut findings[row], thrown);
                                    if findings[row].len() >= CONFIRMATIONS {
                                        return Ok(Verdict::Wrong {
                                            row,
                                            derived: self.gradients[row],
                                            measured,
                                        });
                                    }
                                }
                                // What the scatter explains asks for a longer step like any
                                // rounding; what it does not is confirmed at the next one.
                                confirming |= !findings[row].is_empty();
                                wider += 1;
                            }
                            // Flat at a shorter step, and bent or kinked at this one: the
                            // longer step shows no slope against the flat one.
                            Reading::Open { noise, spread, .. } if flat[row] && spread > noise => {
                                agreed[row] = true;
                            }
                            Reading::Open {
                                noise,
                                spread,
                                tol,
                                loose: within,
                                ..
                            } => {
                                loose[row] |= within;
                                if noise >= spread {
                                    wider += 1;
                                    // Rounding falls with the length of the step.
                                    let mut needed = noise / (tol / 2.0).max(f64::MIN_POSITIVE);
                                    let mut steps = 1;
                                    while needed > f64::from(FACTOR) && steps < WIDEST {
                                        needed /= f64::from(FACTOR);
                                        steps += 1;
                                    }
                                    jump = jump.max(steps);
                                } else {
                                    narrower += 1;
                                }
                            }
                        }
                    }
                    if agreed.iter().all(|done| *done) {
                        return Ok(Verdict::Agrees);
                    }
                    // Only flat rows are left: they are measured at the longest step at
                    // once, which no other row is judged at any more.
                    if (0..count).all(|row| agreed[row] || flat[row]) {
                        jump = jump.max(longest_possible - exponent);
                    }
                }
            }
            // A wrong entry is confirmed at the next length, not one far away.
            if confirming {
                jump = 1;
            }
            tried.insert(exponent);
            let untried = |exponent: &i32| !tried.contains(exponent);
            let target = exponent + jump;
            let longer = (exponent + 1..=longest_possible)
                .filter(untried)
                .filter(|candidate| *candidate <= target)
                .max()
                .or_else(|| (exponent + 1..=longest_possible).find(untried));
            let shorter = (shortest_possible..exponent).rev().find(untried);
            exponent = match (longer, shorter) {
                (Some(longer), Some(_)) if wider >= narrower => longer,
                (Some(longer), None) => longer,
                (_, Some(shorter)) => shorter,
                // No step is left. A row that was flat and that no longer step measured
                // otherwise agrees, and so does a row that no step could measure to its own
                // tolerance but one did to that of a small entry of its row. Neither holds
                // for a row that a step measured as wrong, beyond the scatter of the row.
                (None, None) => {
                    let mut suspect = None;
                    for (row, findings) in findings.iter_mut().enumerate() {
                        if findings.is_empty() {
                            continue;
                        }
                        let place = (self.index, self.element);
                        let thrown = scatter.of(probe, subject, row, place)?;
                        loose[row] |= sift(findings, thrown);
                        if let Some(finding) = findings.last()
                            && !unsteady[row]
                        {
                            suspect = Some((row, self.gradients[row], finding.measured));
                        }
                    }
                    let settled = |row: usize| {
                        agreed[row] || (findings[row].is_empty() && (flat[row] || loose[row]))
                    };
                    return Ok(if (0..count).all(settled) {
                        Verdict::Agrees
                    } else {
                        Verdict::Open { suspect }
                    });
                }
            };
        }
    }

    /// Holds every reading that calls an entry wrong, of a row not `agreed` at an earlier
    /// step, to the same difference taken around three centers close by, a fifth and two
    /// fifths of the step away. A block whose derivative is wrong shows the same slope
    /// there; rounding inside the block, which two steps around one center can show alike
    /// by chance, moves it. A wrong reading whose slope moves there by its margin or more
    /// is open, with that movement as its spread, as across a kink, so that a shorter step
    /// is taken; the others carry it in their uncertainty. The same holds for how far the
    /// derived entry lies from the slope measured around each center, with the block
    /// derived there: it moves where the derivative carries rounding of its own or bends
    /// within the step, not where it is wrong. Gives the rows made open. The readings of
    /// rows already agreed are not used, so they take no runs here.
    fn steady(
        &mut self,
        probe: &mut Probe<'_, '_>,
        subject: &Subject<'_>,
        exponent: i32,
        agreed: &[bool],
        readings: &mut [Reading],
    ) -> Result<Vec<usize>, CheckError> {
        let mut opened = Vec::new();
        // Rows that agreed at an earlier step are decided; their readings are not used.
        let judged = |row: usize, reading: &Reading| {
            !agreed[row] && matches!(reading, Reading::Wrong { .. })
        };
        if !readings
            .iter()
            .enumerate()
            .any(|(row, reading)| judged(row, reading))
        {
            return Ok(opened);
        }
        let step = self.base * FACTOR.powi(exponent);
        let mut slopes: Vec<Vec<f64>> = vec![Vec::with_capacity(4); self.rows.len()];
        let mut reached = true;
        for share in [0.0f32, 0.2, -0.2, 0.4] {
            let center = step * share;
            let ahead = self.run_at(probe, subject, center + step / 2.0, exponent > 0)?;
            let behind = self.run_at(probe, subject, center - step / 2.0, exponent > 0)?;
            let (Some((ahead_at, ahead)), Some((behind_at, behind))) = (ahead, behind) else {
                reached = false;
                break;
            };
            let apart = ahead_at - behind_at;
            // Not a number counts as not apart.
            if apart.is_nan() || apart <= 0.0 {
                reached = false;
                break;
            }
            for (row, slopes) in slopes.iter_mut().enumerate() {
                let (front, _) = self.rows[row].fold(&ahead);
                let (back, _) = self.rows[row].fold(&behind);
                slopes.push((front - back) / apart);
            }
        }
        for (row, reading) in readings.iter_mut().enumerate() {
            if !judged(row, reading) {
                continue;
            }
            let Reading::Wrong {
                measured,
                uncertainty,
                margin,
                tol,
                ..
            } = reading
            else {
                continue;
            };
            let mut moved = if reached {
                range(&slopes[row])
            } else {
                f64::INFINITY
            };
            // The derived entry has to stay as far from the measured slope at the centers
            // close by as at the point: a derivative that is wrong is wrong there too, while
            // the rounding of a derivative computed in `f32`, or a bend narrower than the
            // step, which the slopes over the step do not see, moves it.
            if moved < *margin {
                let mut apart = vec![self.gradients[row] - slopes[row][0]];
                for (place, share) in [0.2f32, -0.2, 0.4].into_iter().enumerate() {
                    match self.derived_at(probe, subject, step * share, exponent > 0, row)? {
                        Some(derived) => apart.push(derived - slopes[row][place + 1]),
                        None => apart.push(f64::INFINITY),
                    }
                }
                moved = moved.max(range(&apart));
            }
            if moved >= *margin {
                opened.push(row);
                *reading = Reading::Open {
                    noise: 0.0,
                    spread: moved.min(f64::MAX),
                    tol: *tol,
                    measured: *measured,
                    uncertainty: *uncertainty + moved.min(f64::MAX),
                    loose: false,
                };
            } else {
                *uncertainty += moved;
            }
        }
        Ok(opened)
    }

    /// The entry of `row` that the block derives with the component moved by `amount`;
    /// `None` where the block has no finite outputs or no gradient there.
    fn derived_at(
        &mut self,
        probe: &mut Probe<'_, '_>,
        subject: &Subject<'_>,
        amount: f32,
        lengthened: bool,
        row: usize,
    ) -> Result<Option<f64>, CheckError> {
        let Some((_, outputs)) = self.run_at(probe, subject, amount, lengthened)? else {
            return Ok(None);
        };
        let block = probe.block;
        let refused = |source| ops_failed(block, source);
        let count = self.point.values(self.variable).map_err(refused)?.len();
        let mut direction = vec![0.0f32; count];
        direction[self.element] = 1.0;
        let moved = self
            .point
            .shifted(self.variable, &direction, amount)
            .map_err(refused)?;
        let derived = derive(
            probe,
            subject,
            &moved,
            &outputs,
            std::slice::from_ref(self.variable),
            self.seed,
            &self.rows[row].weights,
            None,
        );
        // A derivative that cannot be taken there leaves the finding open; it is never
        // a finding of its own.
        Ok(match derived {
            Ok(Ok(gradients)) => gradients
                .first()
                .and_then(|gradient| gradient.get(self.element))
                .map(|slope| f64::from(*slope)),
            _ => None,
        })
    }

    /// The runs and readings at the step `base * FACTOR^exponent`.
    fn step(
        &mut self,
        probe: &mut Probe<'_, '_>,
        subject: &Subject<'_>,
        exponent: i32,
    ) -> Result<Step, CheckError> {
        let step = self.base * FACTOR.powi(exponent);
        if !(step.is_finite() && step > 0.0) {
            return Ok(if exponent > 0 {
                Step::TooLong
            } else {
                Step::TooShort
            });
        }
        let lengthened = exponent > 0;
        let mut positions = [0.0f64; 4];
        let mut runs: Vec<BTreeMap<String, Read>> = Vec::with_capacity(4);
        for (slot, amount) in [step, -step, step / 2.0, -step / 2.0]
            .into_iter()
            .enumerate()
        {
            match self.run_at(probe, subject, amount, lengthened)? {
                Some((position, outputs)) => {
                    positions[slot] = position;
                    runs.push(outputs);
                }
                None => return Ok(Step::TooLong),
            }
        }
        let center = self.at;
        if !(positions[1] < positions[3]
            && positions[3] < center
            && center < positions[2]
            && positions[2] < positions[0])
        {
            return Ok(Step::TooShort);
        }
        let runs: Vec<&BTreeMap<String, Read>> = runs.iter().collect();
        let readings = (0..self.rows.len())
            .map(|row| self.reading(row, &runs, positions, center))
            .collect();
        Ok(Step::Readings(readings))
    }

    /// The reading of one row from the runs `ahead, behind, half ahead, half behind` and
    /// the point itself.
    fn reading(
        &self,
        row: usize,
        runs: &[&BTreeMap<String, Read>],
        positions: [f64; 4],
        center: f64,
    ) -> Reading {
        let fold = |outputs: &BTreeMap<String, Read>| self.rows[row].fold(outputs);
        let (ahead, ahead_rounding) = fold(runs[0]);
        let (behind, behind_rounding) = fold(runs[1]);
        let (half_ahead, half_ahead_rounding) = fold(runs[2]);
        let (half_behind, half_behind_rounding) = fold(runs[3]);
        let (middle, middle_rounding) = fold(self.center);
        let long = positions[0] - positions[1];
        let short = positions[2] - positions[3];
        let right = positions[2] - center;
        let left = center - positions[3];
        let d1 = (ahead - behind) / long;
        let d2 = (half_ahead - half_behind) / short;
        let one_sided_ahead = (half_ahead - middle) / right;
        let one_sided_behind = (middle - half_behind) / left;
        let q1 = (ahead_rounding + behind_rounding) / long;
        let q2 = (half_ahead_rounding + half_behind_rounding) / short;
        let one_sided_rounding = (half_ahead_rounding + middle_rounding) / right
            + (middle_rounding + half_behind_rounding) / left;
        let noise = 2.0 * q2 + q1;
        let curve = (d1 - d2).abs();
        let uncertainty = noise + curve;
        let derived = self.gradients[row];
        // Nothing moved: not a bit of the row at any run of this step.
        let still = [ahead, behind, half_ahead, half_behind]
            .iter()
            .all(|value| value.to_bits() == middle.to_bits());
        // Derived as 0, to within the rounding a derivative computed in `f32` carries next
        // to the other entries of its row: a derivative of a value the block does not
        // depend on can keep a residue of that rounding.
        let silent = still && derived.abs() <= DERIVED_ROUNDING * self.largest_of_row[row];
        let tol = if silent {
            // Nothing moved and nothing is derived: the row is flat at this step where its
            // output rounding would have shown a slope of r per unit of the component, or
            // of r times the largest entry the block derives at this point. Whether it stays
            // flat is decided at longer steps.
            self.relative * self.overall.max(1.0)
        } else {
            self.relative * (derived.abs().max(d2.abs()) + SMALL_ENTRY * self.largest[row])
                + DERIVED_ROUNDING * self.largest[row]
        } + f64::from(f32::MIN_POSITIVE);
        let off_short = (derived - d2).abs();
        let off_long = (derived - d1).abs();
        if off_short + uncertainty <= tol {
            return if silent {
                Reading::Silent { uncertainty }
            } else {
                Reading::Agrees
            };
        }
        let bend = ((one_sided_ahead - one_sided_behind).abs() - one_sided_rounding).max(0.0);
        let loose_tol = self.relative
            * (derived.abs().max(d2.abs()) + SMALL_ENTRY * self.largest_of_row[row])
            + f64::from(f32::MIN_POSITIVE);
        let slack = loose_tol - (off_short + uncertainty);
        // A finding has to stand out from the rounding inside the block as well, of which
        // the two steps show only one sample in `curve`: the difference of the one-sided
        // slopes is another, and it is added before anything is called wrong.
        let doubt = uncertainty + bend;
        if off_short - doubt > tol && off_long - doubt > tol && bend <= off_short / 2.0 {
            return Reading::Wrong {
                measured: d2,
                uncertainty: doubt,
                margin: off_short.min(off_long) - doubt - tol,
                tol,
                apart: short,
                slack,
            };
        }
        Reading::Open {
            noise,
            spread: curve + bend,
            tol,
            measured: d2,
            uncertainty: uncertainty + bend,
            loose: slack >= 0.0,
        }
    }

    /// The outputs of the block with the component moved by `amount`, and where it lies
    /// then. A value that is not finite there is a fault of the block, as it is at the
    /// point, unless the step was `lengthened` beyond the one of the settings; then the
    /// run is `None`: it left the domain of the block.
    fn run_at(
        &mut self,
        probe: &mut Probe<'_, '_>,
        subject: &Subject<'_>,
        amount: f32,
        lengthened: bool,
    ) -> Result<Run, CheckError> {
        if let Some(run) = self.runs.get(&amount.to_bits()) {
            return Ok(run.clone());
        }
        let component = (self.variable, self.element);
        let (position, outputs) =
            run_moved(probe, subject, self.point, component, amount, self.seed)?;
        let result = match beyond(&outputs) {
            Some(what) if !lengthened => return Err(not_finite(probe.block, what)),
            Some(_) => None,
            None => Some((position, outputs)),
        };
        self.runs.insert(amount.to_bits(), result.clone());
        Ok(result)
    }
}

/// Runs the block with one component of `point`, an element of a variable, moved by
/// `amount`. Returns where the component lies then, and the outputs.
fn run_moved(
    probe: &mut Probe<'_, '_>,
    subject: &Subject<'_>,
    point: &Point,
    (variable, element): (&Variable, usize),
    amount: f32,
    seed: u64,
) -> Result<(f64, BTreeMap<String, Read>), CheckError> {
    let block = probe.block;
    let refused = |source| ops_failed(block, source);
    let count = point.values(variable).map_err(refused)?.len();
    let mut direction = vec![0.0f32; count];
    direction[element] = 1.0;
    let moved = point
        .shifted(variable, &direction, amount)
        .map_err(refused)?;
    let position = f64::from(moved.values(variable).map_err(refused)?[element]);
    Ok((position, run(probe, subject, &moved, seed)?))
}

/// Which output of a run next to a probe point holds a value that is not finite, if any.
fn beyond(outputs: &BTreeMap<String, Read>) -> Option<String> {
    outputs
        .iter()
        .find(|(_, output)| !output.is_finite())
        .map(|(name, _)| format!("the output \"{name}\" next to a probe point"))
}

/// Takes out of `findings` those that the scatter `thrown` of their row explains. Says
/// whether one of these, with the scatter in its uncertainty, leaves the entry within the
/// tolerance of a small entry of its whole row.
fn sift(findings: &mut Vec<Finding>, thrown: f64) -> bool {
    let reach = SCATTERS * thrown;
    let mut loose = false;
    findings.retain(|finding| {
        let counts = finding.excess > reach;
        loose |= !counts && reach / finding.apart <= finding.slack;
        counts
    });
    loose
}

/// How far rounding inside the block throws the rows of one probe point (see the
/// documentation of this module). A row is measured when a finding against it is about to
/// count, once for all entries of it.
struct Scatter<'p> {
    point: &'p Point,
    variables: &'p [Variable],
    /// The components measured at the point, each as a variable and an element of it.
    chosen: &'p [(usize, usize)],
    rows: &'p [Row],
    /// The entries the block derives, by row, variable and element.
    derived: &'p [Vec<Vec<f32>>],
    center: &'p BTreeMap<String, Read>,
    seed: u64,
    /// The scatter of the rows measured so far.
    known: BTreeMap<usize, f64>,
}

impl Scatter<'_> {
    /// The scatter of `row`, for a finding against its entry for `component`.
    fn of(
        &mut self,
        probe: &mut Probe<'_, '_>,
        subject: &Subject<'_>,
        row: usize,
        component: (usize, usize),
    ) -> Result<f64, CheckError> {
        if let Some(scatter) = self.known.get(&row) {
            return Ok(*scatter);
        }
        let sample = self.sample(row, component);
        let lengths = SCATTER_SAMPLES.div_ceil(sample.len());
        let mut scatter = 0.0f64;
        for component in sample {
            for length in 0..lengths {
                let share = 1.0 + length as f32 / lengths as f32;
                let residue = self.residue(probe, subject, row, component, share)?;
                scatter = scatter.max(residue);
            }
        }
        self.known.insert(row, scatter);
        Ok(scatter)
    }

    /// The components the scatter of `row` is measured with: of every variable those with
    /// the largest entries in the row, as far as they are not 0, and `component`.
    fn sample(&self, row: usize, component: (usize, usize)) -> Vec<(usize, usize)> {
        let entry = |place: &(usize, usize)| self.derived[row][place.0][place.1].abs();
        let mut sample = Vec::new();
        for variable in 0..self.variables.len() {
            let mut largest: Vec<(usize, usize)> = self
                .chosen
                .iter()
                .copied()
                .filter(|place| place.0 == variable && entry(place) > 0.0)
                .collect();
            // The first of equal entries stays the first.
            largest.sort_by(|one, other| entry(other).total_cmp(&entry(one)));
            largest.truncate(SCATTER_COMPONENTS);
            sample.extend(largest);
        }
        if !sample.contains(&component) {
            sample.push(component);
        }
        sample
    }

    /// How far the value of `row` at the point lies off the cubic through its values at four
    /// points close by, with the component moved, beyond what the rounding of the outputs
    /// explains. `share` lengthens the step. Where `f32` cannot hold the points apart, it is
    /// 0.
    fn residue(
        &self,
        probe: &mut Probe<'_, '_>,
        subject: &Subject<'_>,
        row: usize,
        (index, element): (usize, usize),
        share: f32,
    ) -> Result<f64, CheckError> {
        let block = probe.block;
        let variable = &self.variables[index];
        let base = probe.settings.difference * variable.step_scale;
        let step = base * FACTOR.powi(SCATTER_STEP) * share;
        let values = self
            .point
            .values(variable)
            .map_err(|source| ops_failed(block, source))?;
        let center = f64::from(values[element]);
        let row = &self.rows[row];
        let mut places = [0.0f64; 4];
        let mut folds = [(0.0f64, 0.0f64); 4];
        for (slot, place) in SCATTER_PLACES.into_iter().enumerate() {
            let component = (variable, element);
            let (position, outputs) = run_moved(
                probe,
                subject,
                self.point,
                component,
                step * place,
                self.seed,
            )?;
            if let Some(what) = beyond(&outputs) {
                return Err(not_finite(block, what));
            }
            places[slot] = position;
            folds[slot] = row.fold(&outputs);
        }
        let apart = places[1] < places[3]
            && places[3] < center
            && center < places[2]
            && places[2] < places[0];
        Ok(if apart {
            off_cubic(center, row.fold(self.center), places, folds)
        } else {
            0.0
        })
    }
}

/// How far the value `middle` at `center` lies off the cubic through the values `folds` at
/// four other `places`, beyond what the roundings of the five values explain. Each value
/// comes with its rounding, as [`Row::fold`] gives them.
fn off_cubic(
    center: f64,
    (middle, rounding): (f64, f64),
    places: [f64; 4],
    folds: [(f64, f64); 4],
) -> f64 {
    let mut cubic = 0.0;
    let mut explained = rounding;
    for (slot, (value, rounding)) in folds.into_iter().enumerate() {
        let mut weight = 1.0;
        for (other, place) in places.into_iter().enumerate() {
            if other != slot {
                weight *= (center - place) / (places[slot] - place);
            }
        }
        cubic += weight * value;
        explained += weight.abs() * rounding;
    }
    ((middle - cubic).abs() - explained).max(0.0)
}

/// Runs the block at `point` with every variable watched and derives the outputs folded
/// with `weights`: one gradient per variable, of its type and shape, read to the host. The
/// run is held to the rules of every run: its outputs are finite and the same bits as
/// those of the run at the point, and its inputs and trainable tensors read the values
/// they were given. `instance` is called if given, a fresh instance otherwise. An
/// [`Ops`](crate::Ops) that cannot derive gives the reason the gradient stays unchecked.
#[allow(clippy::too_many_arguments)]
pub(super) fn derive(
    probe: &mut Probe<'_, '_>,
    subject: &Subject<'_>,
    point: &Point,
    outputs: &BTreeMap<String, Read>,
    variables: &[Variable],
    seed: u64,
    weights: &BTreeMap<String, Vec<f32>>,
    instance: Option<&mut dyn Instance>,
) -> Result<Result<Vec<Vec<f32>>, GradientCheck>, CheckError> {
    let block = probe.block;
    let refused = |source| ops_failed(block, source);
    let mut ops = probe.fresh_ops(seed)?;
    let ops = ops.as_mut();
    let mut inputs = upload(ops, &point.inputs).map_err(refused)?;
    let mut params = upload(ops, &point.params).map_err(refused)?;
    let mut watched = Vec::with_capacity(variables.len());
    for variable in variables {
        let tensors: &mut Tensors = if variable.trainable {
            &mut params
        } else {
            &mut inputs
        };
        let plain = tensors
            .get(&variable.name)
            .map_err(|source| block_failed(block, source))?;
        match ops.watch(plain) {
            Ok(tensor) => {
                tensors.insert(&variable.name, tensor);
                watched.push(tensor);
            }
            Err(OpsError::Unsupported { reason, .. }) => {
                return Ok(Err(GradientCheck::NotRun { reason }));
            }
            Err(source) => return Err(refused(source)),
        }
    }

    let results = match instance {
        Some(instance) => instance.call(ops, &inputs, &params, subject.training)?,
        None => {
            let mut fresh = (subject.build)()?;
            fresh.call(ops, &inputs, &params, subject.training)?
        }
    };
    // The run that derives is held to the rules of every run.
    check_unchanged(block, ops, &inputs, &point.inputs, "the input")?;
    check_unchanged(block, ops, &params, &point.params, "the trainable tensor")?;
    check_announced(block, subject, ops, &results)?;
    let mut total = None;
    for (name, output) in outputs {
        let result = results
            .get(name)
            .map_err(|source| block_failed(block, source))?;
        let read = Read::of(ops, result).map_err(refused)?;
        let what = || format!("the output \"{name}\" in the run that derives the gradient");
        if !read.is_finite() {
            return Err(not_finite(block, what()));
        }
        if !read.same_bits(output) {
            return Err(not_deterministic(block, what()));
        }
        if output.dtype != DType::F32 {
            continue;
        }
        let Some(weights) = weights.get(name) else {
            continue;
        };
        if weights.iter().all(|weight| *weight == 0.0) {
            continue;
        }
        let weights = ops.tensor_f32(&output.shape, weights).map_err(refused)?;
        let weighted = ops.mul(result, weights).map_err(refused)?;
        let term = ops.sum(weighted).map_err(refused)?;
        total = Some(match total {
            Some(sum) => ops.add(sum, term).map_err(refused)?,
            None => term,
        });
    }
    let Some(total) = total else {
        return Ok(Err(GradientCheck::NotApplicable));
    };
    let gradients = match ops.gradients(total, &watched) {
        Ok(gradients) => gradients,
        Err(OpsError::Unsupported { reason, .. }) => {
            return Ok(Err(GradientCheck::NotRun { reason }));
        }
        Err(source) => return Err(refused(source)),
    };
    if gradients.len() != variables.len() {
        return Err(refused(OpsError::Shape {
            operation: "gradients",
            reason: format!(
                "{} gradients came back for {} tensors",
                gradients.len(),
                variables.len()
            ),
        }));
    }
    let mut read = Vec::with_capacity(variables.len());
    for (variable, gradient) in variables.iter().zip(gradients) {
        let what = || format!("the gradient with respect to {}", variable.label());
        let dtype = ops.dtype(gradient).map_err(refused)?;
        if dtype != DType::F32 {
            return Err(refused(OpsError::DType {
                operation: "gradients",
                expected: DType::F32,
                found: dtype,
            }));
        }
        let shape = ops.shape(gradient).map_err(refused)?;
        let expected = point.shape(variable).map_err(refused)?;
        if shape != expected {
            return Err(refused(OpsError::Shape {
                operation: "gradients",
                reason: format!(
                    "{} has the shape {shape:?}, the tensor has the shape {expected:?}",
                    what()
                ),
            }));
        }
        let values = ops.read(gradient).map_err(refused)?;
        if !values.iter().all(|slope| slope.is_finite()) {
            return Err(not_finite(block, what()));
        }
        read.push(values);
    }
    Ok(Ok(read))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_component_is_measured_up_to_the_limit_and_a_random_share_beyond_it() {
        assert_eq!(components(&[3, 2], 0).len(), 5);
        let many = components(&[MAX_COMPONENTS, 10], 7);
        assert_eq!(many.len(), MAX_COMPONENTS);
        let mut seen = many.clone();
        seen.dedup();
        assert_eq!(seen.len(), MAX_COMPONENTS, "no component twice");
        assert_ne!(many, components(&[MAX_COMPONENTS, 10], 8));
    }

    #[test]
    fn the_spacing_of_a_large_value_is_its_own() {
        assert_eq!(spacing(1.0), f64::from(f32::EPSILON));
        assert_eq!(spacing(300.0), 2.0f64.powi(-15));
    }

    #[test]
    fn a_group_folds_its_own_elements_to_the_weighted_sum_of_all_of_them() {
        let mut generator = Generator::new(3);
        let outputs = BTreeMap::from([("one", 130), ("other", 70)].map(|(name, count)| {
            let output = Read {
                dtype: DType::F32,
                shape: vec![count],
                values: (0..count).map(|_| generator.uniform(-9.0, 9.0)).collect(),
                whole: Vec::new(),
            };
            (name.to_owned(), output)
        }));
        let rows = rows(&outputs, 11);
        assert_eq!(rows.len(), MAX_ROWS);
        let mut found = 0;
        for row in &rows {
            assert!(row.single.is_none());
            found += row.elements.values().map(Vec::len).sum::<usize>();
            let (mut value, mut rounding) = (0.0, 0.0);
            for (name, weights) in &row.weights {
                for (output, weight) in outputs[name].values.iter().zip(weights) {
                    value += f64::from(*output) * f64::from(*weight);
                    rounding += spacing(*output) / 2.0 * f64::from(weight.abs());
                }
            }
            assert_eq!(row.fold(&outputs), (value, rounding));
        }
        assert_eq!(found, 200, "every element lies in one group");
    }

    #[test]
    fn a_cubic_has_no_residue_and_a_thrown_value_has_its_own() {
        let cubic = |x: f64| 1.0 + 2.0 * x - 3.0 * x * x + 5.0 * x * x * x;
        let center = 0.3;
        let places = SCATTER_PLACES.map(|place| center + 0.1 * f64::from(place));
        let rounded = |rounding: f64| places.map(|place| (cubic(place), rounding));
        assert!(off_cubic(center, (cubic(center), 0.0), places, rounded(0.0)) < 1e-14);
        let thrown = off_cubic(center, (cubic(center) + 1e-3, 0.0), places, rounded(0.0));
        assert!((thrown - 1e-3).abs() < 1e-14, "{thrown}");
        // The roundings of the five values explain it.
        let explained = off_cubic(center, (cubic(center) + 1e-3, 1e-3), places, rounded(1e-3));
        assert_eq!(explained, 0.0);
    }

    #[test]
    fn a_finding_counts_only_beyond_the_scatter_of_its_row() {
        let finding = |excess: f64, slack: f64| Finding {
            measured: 0.0,
            excess,
            apart: 0.5,
            slack,
        };
        let mut findings = vec![finding(1.0, 0.0), finding(SCATTERS + 1.0, 0.0)];
        assert!(!sift(&mut findings, 1.0));
        assert_eq!(findings.len(), 1, "the second one stands out");
        // Without scatter every finding counts.
        assert!(!sift(&mut findings, 0.0));
        assert_eq!(findings.len(), 1);
        // The scatter over the distance of 0.5 is within the slack.
        let mut small = vec![finding(1.0, 2.0 * SCATTERS)];
        assert!(sift(&mut small, 1.0));
        assert!(small.is_empty());
    }
}
