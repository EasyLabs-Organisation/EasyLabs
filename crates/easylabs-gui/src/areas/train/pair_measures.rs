//! What a run on preference pairs measures beside its loss: how often the model finds the
//! preferred answer more likely than the rejected one.
//!
//! The core asks this of the pairs held out before the first step and wherever a checkpoint
//! is due, and at every step of the pairs of that step. Only the pairs held out say whether
//! the training helped: the model never learned from them, and they are the same pairs each
//! time. Like the loss curve, nothing here grows with the length of the run.

use super::curve::Curve;
use easylabs_ir::Measure;

/// The share over the pairs of one step, before that step changed the model.
const OF_STEP: &str = "chosen_share";
/// The share over all pairs held out.
const HELD_OUT: &str = "held_out_chosen_share";
/// The share of the pairs of one step that moved towards the preferred answer since the
/// start. It is 0 at the start, so it is no value from before the training.
const MOVED: &str = "reference_share";

/// What is known of the pairs held out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HeldOut {
    /// They are measured before the first step, which has not been reached yet.
    Waiting,
    /// The dataset holds no pairs back.
    Nothing,
    /// The run went on without the part of its log that says it.
    NotRead,
    /// They were measured.
    Measured {
        /// Before the first step; none if the run went on without that part of its log.
        before: Option<f64>,
        /// At the last checkpoint, with its step; none before the first one.
        now: Option<(u64, f64)>,
    },
}

/// What a run on pairs measured so far.
#[derive(Debug, Clone, PartialEq)]
pub struct PairMeasures {
    of_steps: Curve,
    held_out: Curve,
    before: Option<f64>,
    moved: Option<f64>,
    /// Whether the start of the run was seen, where the pairs held out are measured first.
    seen_start: bool,
}

impl PairMeasures {
    /// Nothing measured yet; each curve keeps at most `capacity` marks.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            of_steps: Curve::with_capacity(capacity),
            held_out: Curve::with_capacity(capacity),
            before: None,
            moved: None,
            seen_start: false,
        }
    }

    /// Whether `values` are the measures of a run on pairs.
    pub fn are_known(values: &[Measure]) -> bool {
        let known = [OF_STEP, HELD_OUT, MOVED];
        values
            .iter()
            .any(|measure| known.contains(&measure.name.as_str()))
    }

    /// Notes that the run just began: what the model says at the start is on its way.
    pub fn begins(&mut self) {
        self.seen_start = true;
    }

    /// Takes in what was measured at `step`; says whether something changed.
    pub fn take(&mut self, step: u64, values: &[Measure]) -> bool {
        let mut changed = false;
        for measure in values {
            changed |= match measure.name.as_str() {
                OF_STEP => self.of_steps.push(step, measure.value),
                HELD_OUT => {
                    if step == 0 {
                        self.before = Some(measure.value);
                    }
                    self.held_out.push(step, measure.value)
                }
                MOVED => self.moved.replace(measure.value) != Some(measure.value),
                _ => false,
            };
        }
        changed
    }

    /// Forgets what was measured after `step`: the run goes on from there.
    pub fn keep_until(&mut self, step: u64) {
        self.of_steps.keep_until(step);
        self.held_out.keep_until(step);
        self.moved = None;
    }

    /// What is known of the pairs held out.
    pub fn held_out(&self) -> HeldOut {
        let now = self.held_out.last().filter(|(step, _)| *step > 0);
        if self.before.is_some() || now.is_some() {
            return HeldOut::Measured {
                before: self.before,
                now,
            };
        }
        if !self.seen_start {
            HeldOut::NotRead
        } else if self.of_steps.steps().is_some() {
            HeldOut::Nothing
        } else {
            HeldOut::Waiting
        }
    }

    /// The share over the pairs of each step.
    pub fn of_steps(&self) -> &Curve {
        &self.of_steps
    }

    /// The share over the pairs held out, from the step 0 on.
    pub fn of_held_out(&self) -> &Curve {
        &self.held_out
    }

    /// The share of the pairs of the last step that moved towards the preferred answer
    /// since the start.
    pub fn moved(&self) -> Option<f64> {
        self.moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(named: &[(&str, f64)]) -> Vec<Measure> {
        named
            .iter()
            .map(|(name, value)| Measure {
                name: (*name).to_owned(),
                value: *value,
            })
            .collect()
    }

    #[test]
    fn before_and_now_are_the_pairs_held_out_and_nothing_else() {
        let mut pairs = PairMeasures::with_capacity(64);
        assert_eq!(pairs.held_out(), HeldOut::NotRead);
        pairs.begins();
        assert_eq!(pairs.held_out(), HeldOut::Waiting);
        assert!(pairs.take(0, &values(&[(HELD_OUT, 0.5)])));
        let before = HeldOut::Measured {
            before: Some(0.5),
            now: None,
        };
        assert_eq!(pairs.held_out(), before);
        // The numbers of a step say nothing about before and now.
        assert!(pairs.take(1, &values(&[(OF_STEP, 0.25), (MOVED, 0.0)])));
        assert_eq!(pairs.held_out(), before);
        assert_eq!(pairs.moved(), Some(0.0));
        pairs.take(2, &values(&[(OF_STEP, 0.5), (HELD_OUT, 0.75)]));
        let after = HeldOut::Measured {
            before: Some(0.5),
            now: Some((2, 0.75)),
        };
        assert_eq!(pairs.held_out(), after);
        assert_eq!(pairs.of_steps().steps(), Some((1, 2)));
    }

    #[test]
    fn a_run_that_goes_on_forgets_what_came_after_its_checkpoint() {
        let mut pairs = PairMeasures::with_capacity(64);
        pairs.begins();
        pairs.take(0, &values(&[(HELD_OUT, 0.5)]));
        pairs.take(2, &values(&[(HELD_OUT, 0.75), (MOVED, 1.0)]));
        pairs.take(4, &values(&[(HELD_OUT, 1.0)]));
        pairs.keep_until(2);
        assert_eq!(pairs.moved(), None);
        let back = |now| HeldOut::Measured {
            before: Some(0.5),
            now,
        };
        assert_eq!(pairs.held_out(), back(Some((2, 0.75))));
        // From the very start: only what was measured before the first step stays.
        pairs.keep_until(0);
        assert_eq!(pairs.held_out(), back(None));
    }

    #[test]
    fn a_dataset_that_holds_nothing_back_is_told_from_a_log_not_read() {
        let mut pairs = PairMeasures::with_capacity(64);
        pairs.take(7, &values(&[(OF_STEP, 1.0)]));
        assert_eq!(pairs.held_out(), HeldOut::NotRead);
        pairs.begins();
        assert_eq!(pairs.held_out(), HeldOut::Nothing);
        assert!(PairMeasures::are_known(&values(&[(MOVED, 1.0)])));
        assert!(!PairMeasures::are_known(&values(&[("other", 1.0)])));
    }
}
