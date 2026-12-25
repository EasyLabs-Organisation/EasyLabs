//! The loss curve of a run as its log tells it, with every value kept, also those that are
//! not finite, and the curve prepared for drawing.
//!
//! A value that is not finite (NaN or infinite) is never bridged: the line stops before it
//! and starts again after it, and the value is marked at its step. Smoothing and thinning
//! work on each finite piece on its own, so neither reaches across such a value. Both come
//! from `easylabs-compare`: the adjusted exponential mean or the moving average, and the
//! M4 thinning that keeps every peak and dip.

use easylabs_compare::{CompareError, CurvePoint, LossCurve, Smoothing};
use easylabs_ir::Event;
#[cfg(test)]
use easylabs_ir::EventLog;

/// The most values that are not finite which are marked one by one; the rest is counted.
pub const MAX_MARKS: usize = 256;

/// One loss of a run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawPoint {
    /// The step.
    pub step: u64,
    /// The loss; may be NaN or infinite.
    pub value: f64,
}

/// Why a curve ends before the end of its log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveProblem {
    /// Event `event` (counted from 1) states step `found`, which does not rise above step
    /// `previous`; the curve ends before it.
    StepsBackwards {
        /// The event.
        event: usize,
        /// The step reached before.
        previous: u64,
        /// The step it states.
        found: u64,
    },
    /// The log holds more losses than the area keeps of one run; the curve ends after
    /// `kept` points.
    TooLong {
        /// The points kept.
        kept: usize,
    },
}

/// The losses of a run, step by step, as they stand after the last resume.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RawCurve {
    /// The points on rising steps.
    pub points: Vec<RawPoint>,
    /// Why the curve ends early, if it does.
    pub problem: Option<CurveProblem>,
}

/// Reads the losses out of the events of a run as they stream by, and keeps only them.
#[derive(Debug)]
pub struct CurveReader {
    curve: RawCurve,
    max_points: usize,
    /// How many events went by.
    events: usize,
}

impl CurveReader {
    /// A reader that keeps at most `max_points` losses.
    pub fn new(max_points: usize) -> Self {
        Self {
            curve: RawCurve::default(),
            max_points,
            events: 0,
        }
    }

    /// Takes the next event in. A resume at step `s` drops the points above `s`, since those
    /// steps are done again; an end event adds its loss only if its step has no point yet.
    /// Once the curve ended early ([`RawCurve::problem`]), further events change nothing.
    pub fn take(&mut self, event: &Event) {
        self.events += 1;
        let curve = &mut self.curve;
        if curve.problem.is_some() {
            return;
        }
        let (step, loss) = match event {
            Event::Started { step, .. } => {
                curve.points.retain(|point| point.step <= *step);
                return;
            }
            Event::Step { step, loss, .. } => (*step, *loss),
            Event::Finished { step, loss } => {
                if curve.points.last().is_some_and(|last| last.step == *step) {
                    return;
                }
                (*step, *loss)
            }
            Event::Parameters { .. }
            | Event::Measures { .. }
            | Event::Checkpoint { .. }
            | Event::File { .. }
            | Event::Failed { .. }
            | Event::Cancelled { .. } => return,
        };
        if let Some(last) = curve.points.last()
            && step <= last.step
        {
            curve.problem = Some(CurveProblem::StepsBackwards {
                event: self.events,
                previous: last.step,
                found: step,
            });
        } else if curve.points.len() >= self.max_points {
            curve.problem = Some(CurveProblem::TooLong {
                kept: curve.points.len(),
            });
        } else {
            curve.points.push(RawPoint { step, value: loss });
        }
    }

    /// The curve of the events taken in.
    pub fn finish(self) -> RawCurve {
        self.curve
    }
}

impl RawCurve {
    /// The losses of `log`, keeping at most `max_points`, read as [`CurveReader`] reads them.
    #[cfg(test)]
    pub fn from_log(log: &EventLog, max_points: usize) -> Self {
        let mut reader = CurveReader::new(max_points);
        for event in &log.events {
            reader.take(event);
        }
        reader.finish()
    }

    /// The number of losses that are not finite.
    pub fn non_finite(&self) -> usize {
        self.points
            .iter()
            .filter(|point| !point.value.is_finite())
            .count()
    }

    /// The last loss, finite or not.
    pub fn last(&self) -> Option<RawPoint> {
        self.points.last().copied()
    }

    /// The first loss, finite or not.
    pub fn first(&self) -> Option<RawPoint> {
        self.points.first().copied()
    }

    /// The lowest finite loss; the first of equal ones.
    pub fn best(&self) -> Option<RawPoint> {
        self.points
            .iter()
            .copied()
            .filter(|point| point.value.is_finite())
            .reduce(|best, point| {
                if point.value < best.value {
                    point
                } else {
                    best
                }
            })
    }
}

/// A curve ready to draw.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DisplayCurve {
    /// The pieces of the curve between values that are not finite, each smoothed and
    /// thinned on its own. A line is drawn within a piece, never between two.
    pub pieces: Vec<Vec<CurvePoint>>,
    /// The values that are not finite, at most [`MAX_MARKS`] of them, marked at their step.
    pub marks: Vec<RawPoint>,
    /// The number of values that are not finite in all.
    pub non_finite: usize,
    /// Whether the pieces are smoothed.
    pub smoothed: bool,
    /// Whether points were left out for drawing (the M4 thinning keeps every peak).
    pub thinned: bool,
}

/// Prepares `curve` for drawing: cut at every value that is not finite, each piece
/// smoothed as `smoothing` says and thinned to its share of `budget` points (at least 4
/// per piece).
pub fn display(
    curve: &RawCurve,
    smoothing: Smoothing,
    budget: usize,
) -> Result<DisplayCurve, CompareError> {
    let mut shown = DisplayCurve {
        smoothed: smoothing != Smoothing::None,
        ..DisplayCurve::default()
    };
    let mut pieces: Vec<Vec<CurvePoint>> = Vec::new();
    let mut current: Vec<CurvePoint> = Vec::new();
    for point in &curve.points {
        if point.value.is_finite() {
            current.push(CurvePoint {
                step: point.step,
                value: point.value,
            });
        } else {
            shown.non_finite += 1;
            if shown.marks.len() < MAX_MARKS {
                shown.marks.push(*point);
            }
            if !current.is_empty() {
                pieces.push(std::mem::take(&mut current));
            }
        }
    }
    if !current.is_empty() {
        pieces.push(current);
    }
    let finite: usize = pieces.iter().map(Vec::len).sum();
    for piece in pieces {
        let share = budget
            .saturating_mul(piece.len())
            .checked_div(finite)
            .unwrap_or(budget)
            .max(4);
        let length = piece.len();
        let smoothed = LossCurve::new(piece)?.smoothed(&smoothing)?;
        let points = if length > share {
            shown.thinned = true;
            smoothed.thinned(share)?.points().to_vec()
        } else {
            smoothed.points().to_vec()
        };
        shown.pieces.push(points);
    }
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::SCHEMA_VERSION;

    fn started(step: u64) -> Event {
        Event::Started {
            schema_version: SCHEMA_VERSION,
            run_id: "run-1".to_owned(),
            step,
            device: "cpu".to_owned(),
            inputs_sha256: None,
        }
    }

    fn step(step: u64, loss: f64) -> Event {
        Event::Step {
            step,
            loss,
            learning_rate: 0.01,
        }
    }

    fn read(events: Vec<Event>) -> RawCurve {
        let log = EventLog {
            events,
            torn_tail: false,
        };
        RawCurve::from_log(&log, 1_000)
    }

    fn steps(curve: &RawCurve) -> Vec<u64> {
        curve.points.iter().map(|point| point.step).collect()
    }

    #[test]
    fn a_resume_drops_the_steps_that_are_done_again() {
        let curve = read(vec![
            started(0),
            step(1, 3.0),
            step(2, 2.0),
            step(3, 1.5),
            started(2),
            step(3, 1.4),
            Event::Finished { step: 3, loss: 1.4 },
        ]);
        assert_eq!(steps(&curve), [1, 2, 3]);
        assert_eq!(curve.last().unwrap().value, 1.4);
        assert_eq!(curve.problem, None);
    }

    #[test]
    fn values_that_are_not_finite_are_kept_and_counted() {
        let curve = read(vec![
            started(0),
            step(1, 3.0),
            step(2, f64::NAN),
            step(3, f64::INFINITY),
            step(4, 1.0),
        ]);
        assert_eq!(curve.non_finite(), 2);
        assert_eq!(curve.best().unwrap().step, 4);
        assert!(curve.points[1].value.is_nan());
    }

    #[test]
    fn the_last_loss_is_shown_even_if_it_is_not_finite() {
        let curve = read(vec![started(0), step(1, 3.0), step(2, f64::NAN)]);
        assert!(curve.last().unwrap().value.is_nan());
        assert_eq!(curve.best().unwrap().value, 3.0);
    }

    #[test]
    fn steps_that_run_backwards_end_the_curve() {
        let curve = read(vec![started(0), step(1, 3.0), step(2, 2.0), step(2, 1.0)]);
        assert_eq!(steps(&curve), [1, 2]);
        assert_eq!(
            curve.problem,
            Some(CurveProblem::StepsBackwards {
                event: 4,
                previous: 2,
                found: 2
            })
        );
    }

    #[test]
    fn a_long_log_is_cut_and_says_so() {
        let mut events = vec![started(0)];
        events.extend((1..=50).map(|at| step(at, 1.0 / at as f64)));
        let log = EventLog {
            events,
            torn_tail: false,
        };
        let curve = RawCurve::from_log(&log, 10);
        assert_eq!(curve.points.len(), 10);
        assert_eq!(curve.problem, Some(CurveProblem::TooLong { kept: 10 }));
    }

    #[test]
    fn the_line_is_never_drawn_across_a_value_that_is_not_finite() {
        let curve = read(vec![
            started(0),
            step(1, 3.0),
            step(2, 2.0),
            step(3, f64::NAN),
            step(4, 1.0),
            step(5, 0.5),
        ]);
        let shown = display(&curve, Smoothing::None, 100).unwrap();
        assert_eq!(shown.pieces.len(), 2);
        assert_eq!(shown.pieces[0].last().unwrap().step, 2);
        assert_eq!(shown.pieces[1].first().unwrap().step, 4);
        assert_eq!(shown.marks.len(), 1);
        assert_eq!(shown.marks[0].step, 3);
        assert_eq!(shown.non_finite, 1);
    }

    #[test]
    fn smoothing_starts_again_after_a_gap() {
        let curve = read(vec![
            started(0),
            step(1, 4.0),
            step(2, 2.0),
            step(3, f64::NAN),
            step(4, 10.0),
            step(5, 20.0),
        ]);
        let shown = display(&curve, Smoothing::MovingAverage { window: 2 }, 100).unwrap();
        assert!(shown.smoothed);
        let values: Vec<f64> = shown.pieces[1].iter().map(|point| point.value).collect();
        // The first point after the gap is not pulled toward the values before it.
        assert_eq!(values, [10.0, 15.0]);
    }

    #[test]
    fn a_long_curve_is_thinned_without_losing_its_peak() {
        let mut events = vec![started(0)];
        events.extend((1..=10_000).map(|at| {
            let loss = if at == 5_000 { 99.0 } else { 1.0 };
            step(at, loss)
        }));
        let curve = read_long(events);
        let shown = display(&curve, Smoothing::None, 400).unwrap();
        assert!(shown.thinned);
        let points = &shown.pieces[0];
        assert!(points.len() <= 400);
        assert!(points.iter().any(|point| point.value == 99.0));
        assert_eq!(points.last().unwrap().step, 10_000);
    }

    fn read_long(events: Vec<Event>) -> RawCurve {
        let log = EventLog {
            events,
            torn_tail: false,
        };
        RawCurve::from_log(&log, 100_000)
    }
}
