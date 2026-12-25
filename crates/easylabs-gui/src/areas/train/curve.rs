//! The loss curve of a run, kept in bounded memory, and its reduction to the columns of a
//! drawing.
//!
//! Every step goes into a mark. When there are more marks than the capacity, neighbours
//! are merged pairwise; a merged mark keeps the lowest and highest loss and how many steps
//! had no finite loss, so a spike or a step without a number never disappears, however long
//! the run. A mark with such a step breaks the line: the drawing never bridges it.

use super::number::NotFinite;

/// How many marks a curve keeps unless told otherwise.
pub const CURVE_CAPACITY: usize = 4096;

/// The fewest marks a curve may be asked to keep.
const LEAST_CAPACITY: usize = 16;

/// One or more steps of the curve, side by side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    /// The first step in the mark.
    pub first: u64,
    /// The last step in the mark.
    pub last: u64,
    /// The lowest finite loss; `INFINITY` if there is none.
    pub low: f64,
    /// The highest finite loss; `NEG_INFINITY` if there is none.
    pub high: f64,
    /// The lowest loss above 0, for a logarithmic axis; `INFINITY` if there is none.
    pub low_positive: f64,
    /// The finite loss of the last step that had one.
    pub end: f64,
    /// How many steps had a finite loss.
    pub finite: u64,
    /// How many finite losses were 0 or below (not shown on a logarithmic axis).
    pub not_positive: u64,
    /// How many steps had no finite loss.
    pub not_finite: u64,
    /// The kind of the first of them.
    pub kind: Option<NotFinite>,
}

impl Mark {
    fn of(step: u64, loss: f64) -> Self {
        let kind = NotFinite::of(loss);
        let finite = kind.is_none();
        Self {
            first: step,
            last: step,
            low: if finite { loss } else { f64::INFINITY },
            high: if finite { loss } else { f64::NEG_INFINITY },
            low_positive: if finite && loss > 0.0 {
                loss
            } else {
                f64::INFINITY
            },
            end: if finite { loss } else { f64::NAN },
            finite: u64::from(finite),
            not_positive: u64::from(finite && loss <= 0.0),
            not_finite: u64::from(!finite),
            kind,
        }
    }

    fn merge(self, later: Self) -> Self {
        Self {
            first: self.first,
            last: later.last,
            low: self.low.min(later.low),
            high: self.high.max(later.high),
            low_positive: self.low_positive.min(later.low_positive),
            end: if later.finite > 0 {
                later.end
            } else {
                self.end
            },
            finite: self.finite + later.finite,
            not_positive: self.not_positive + later.not_positive,
            not_finite: self.not_finite + later.not_finite,
            kind: self.kind.or(later.kind),
        }
    }
}

/// The loss of every step of a run, in at most a fixed number of marks.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    marks: Vec<Mark>,
    capacity: usize,
}

impl Default for Curve {
    fn default() -> Self {
        Self::with_capacity(CURVE_CAPACITY)
    }
}

impl Curve {
    /// An empty curve that keeps at most `capacity` marks (at least 16).
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            marks: Vec::new(),
            capacity: capacity.max(LEAST_CAPACITY),
        }
    }

    /// Adds the loss of `step`. A step at or before the last one is ignored, so a feed
    /// that repeats a line changes nothing; says whether the curve changed.
    pub fn push(&mut self, step: u64, loss: f64) -> bool {
        if self.marks.last().is_some_and(|mark| step <= mark.last) {
            return false;
        }
        self.marks.push(Mark::of(step, loss));
        if self.marks.len() > self.capacity {
            self.compact();
        }
        true
    }

    /// Forgets the steps after `step`: a run resumed from a checkpoint goes on from there.
    /// A merged mark that reaches over `step` is kept up to `step` as a whole.
    pub fn keep_until(&mut self, step: u64) {
        self.marks.retain(|mark| mark.first <= step);
        if let Some(mark) = self.marks.last_mut() {
            mark.last = mark.last.min(step);
        }
    }

    /// Merges neighbours pairwise; halves the number of marks.
    fn compact(&mut self) {
        let mut merged = Vec::with_capacity(self.marks.len() / 2 + 1);
        for pair in self.marks.chunks(2) {
            merged.push(match pair {
                [one, two] => one.merge(*two),
                [one] => *one,
                _ => continue,
            });
        }
        self.marks = merged;
    }

    /// The most marks the curve keeps.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The last step that had a finite value, with that value; none if the last mark has
    /// none. (Of merged marks it is the last step of the mark.)
    pub fn last(&self) -> Option<(u64, f64)> {
        let mark = self.marks.last()?;
        (mark.finite > 0).then_some((mark.last, mark.end))
    }

    /// The finite losses in the order of their steps; of steps kept together in one mark, the
    /// last one.
    pub fn losses(&self) -> Vec<f64> {
        let with_loss = self.marks.iter().filter(|mark| mark.finite > 0);
        with_loss.map(|mark| mark.end).collect()
    }

    /// The marks, in order of their steps.
    #[cfg(test)]
    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    /// The first and the last step.
    pub fn steps(&self) -> Option<(u64, u64)> {
        Some((self.marks.first()?.first, self.marks.last()?.last))
    }

    /// The lowest and highest finite loss (above 0 if `positive`), if there is one.
    pub fn range(&self, positive: bool) -> Option<(f64, f64)> {
        let low = self
            .marks
            .iter()
            .map(|mark| {
                if positive {
                    mark.low_positive
                } else {
                    mark.low
                }
            })
            .fold(f64::INFINITY, f64::min);
        let high = self
            .marks
            .iter()
            .map(|mark| mark.high)
            .fold(f64::NEG_INFINITY, f64::max);
        (low.is_finite() && high.is_finite() && high >= low).then_some((low, high))
    }

    /// How many steps had no finite loss, and the first of them with its kind.
    pub fn not_finite(&self) -> (u64, Option<(u64, NotFinite)>) {
        let count = self.marks.iter().map(|mark| mark.not_finite).sum();
        let first = self
            .marks
            .iter()
            .find_map(|mark| mark.kind.map(|kind| (mark.first, kind)));
        (count, first)
    }

    /// The marks reduced to `columns` columns over the steps `from..=to`, each column the
    /// marks it covers merged. The columns follow the steps asked for, not the marks there
    /// are, so a gap before the range does not squeeze the range into one column.
    pub fn columns(&self, from: u64, to: u64, columns: usize) -> Vec<Column> {
        let columns = columns.max(1);
        let span = to.saturating_sub(from).max(1) as f64;
        let mut found: Vec<Column> = Vec::new();
        for mark in &self.marks {
            if mark.last < from || mark.first > to {
                continue;
            }
            let middle = (mark.first.max(from) + mark.last.min(to)) as f64 / 2.0;
            let place = ((middle - from as f64) / span * (columns - 1) as f64).round();
            let index = (place.max(0.0) as usize).min(columns - 1);
            match found.last_mut() {
                Some(column) if column.index == index => column.mark = column.mark.merge(*mark),
                _ => found.push(Column { index, mark: *mark }),
            }
        }
        found
    }
}

/// One column of a drawing of the curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    /// Its place from the left, from 0.
    pub index: usize,
    /// What it covers.
    pub mark: Mark,
}

impl Column {
    /// Whether the line may be drawn into this column from the one before: only if both
    /// have finite losses and no step without one.
    pub fn joins(&self, before: &Column) -> bool {
        self.mark.not_finite == 0
            && before.mark.not_finite == 0
            && self.mark.finite > 0
            && before.mark.finite > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_without_a_finite_loss_breaks_the_line() {
        let mut curve = Curve::default();
        curve.push(1, 1.0);
        curve.push(2, f64::NAN);
        curve.push(3, 1.0);
        let columns = curve.columns(1, 3, 10);
        assert_eq!(columns.len(), 3);
        assert!(!columns[1].joins(&columns[0]));
        assert!(!columns[2].joins(&columns[1]));
        assert_eq!(curve.not_finite(), (1, Some((2, NotFinite::Nan))));
        assert_eq!(curve.range(false), Some((1.0, 1.0)));
    }

    #[test]
    fn a_repeated_step_changes_nothing() {
        let mut curve = Curve::default();
        assert!(curve.push(1, 2.0));
        assert!(!curve.push(1, 3.0));
        assert!(!curve.push(0, 3.0));
        assert_eq!(curve.marks().len(), 1);
    }

    #[test]
    fn the_curve_stays_bounded_and_keeps_spikes_and_gaps() {
        let mut curve = Curve::with_capacity(16);
        for step in 1..=10_000_u64 {
            let loss = match step {
                5_000 => 100.0,
                7_000 => f64::INFINITY,
                _ => 1.0,
            };
            curve.push(step, loss);
        }
        assert!(curve.marks().len() <= 16);
        assert_eq!(curve.range(false), Some((1.0, 100.0)));
        assert_eq!(
            curve.not_finite(),
            (
                1,
                Some((curve_first_with_gap(&curve), NotFinite::PlusInfinity))
            )
        );
        assert_eq!(curve.steps(), Some((1, 10_000)));
    }

    fn curve_first_with_gap(curve: &Curve) -> u64 {
        curve
            .marks()
            .iter()
            .find(|mark| mark.not_finite > 0)
            .map(|mark| mark.first)
            .unwrap()
    }

    #[test]
    fn columns_follow_the_range_not_the_marks() {
        let mut curve = Curve::default();
        curve.push(0, 100.0);
        for step in 1_000_000..1_001_000_u64 {
            curve.push(step, if step % 2 == 0 { 1.0 } else { 2.0 });
        }
        let columns = curve.columns(1_000_000, 1_000_999, 50);
        assert_eq!(columns.len(), 50);
    }

    #[test]
    fn a_resumed_run_forgets_the_steps_after_its_checkpoint() {
        let mut curve = Curve::default();
        for step in 1..=10 {
            curve.push(step, step as f64);
        }
        curve.keep_until(4);
        assert_eq!(curve.steps(), Some((1, 4)));
        assert!(curve.push(5, 0.5));
    }

    #[test]
    fn a_logarithmic_range_leaves_out_what_is_not_above_zero() {
        let mut curve = Curve::default();
        curve.push(1, -1.0);
        curve.push(2, 0.5);
        assert_eq!(curve.range(true), Some((0.5, 0.5)));
        assert_eq!(curve.marks()[0].not_positive, 1);
    }
}
