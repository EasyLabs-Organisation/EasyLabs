//! What the area knows of one run: built from its events as they come or from its log,
//! with the honest answers to "which way does the loss go" and "how long is left".
//!
//! Nothing here grows with the length of the run: the curve is bounded, and only the last
//! steps are kept for the trend and the pace.

use super::curve::Curve;
use super::number::NotFinite;
use super::pair_measures::PairMeasures;
use easylabs_ir::{Event, RunFileKind};
use easylabs_workbench::{loss_trend, loss_trend_at_end};
use std::collections::VecDeque;

/// How many of the last steps the trend compares with as many steps before.
pub const TREND_WINDOW: usize = 10;
/// Which part of a finished run its end is: one of so many.
const END_SHARE: usize = 5;
/// How many of the last steps the pace is measured over.
const PACE_STEPS: usize = 32;
/// No step takes longer than this: a worker that says nothing for so long is ended. In a longer
/// gap between two steps nothing was computed, for example because the computer slept.
const LONGEST_STEP_MS: u64 = 15 * 60_000;
/// A minute in milliseconds.
const MINUTE_MS: u64 = 60_000;

/// When the area stops trusting a run that says nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// A step is overdue after this many times the usual time between steps …
    pub stall_factor: u64,
    /// … but never before this many milliseconds.
    pub stall_least_ms: u64,
    /// A running job that sent nothing at all for this long is called silent.
    pub silent_ms: u64,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            stall_factor: 5,
            stall_least_ms: 15_000,
            silent_ms: 60_000,
        }
    }
}

/// Which way the loss is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trend {
    /// Lower than before.
    Falling,
    /// Higher than before.
    Rising,
    /// About the same.
    Flat,
    /// The last loss is not a finite number: there is no way to go.
    NotFinite(NotFinite),
}

impl From<easylabs_workbench::Trend> for Trend {
    fn from(trend: easylabs_workbench::Trend) -> Self {
        match trend {
            easylabs_workbench::Trend::Falling => Self::Falling,
            easylabs_workbench::Trend::Rising => Self::Rising,
            easylabs_workbench::Trend::Flat => Self::Flat,
        }
    }
}

/// How the run ended, as its events say.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// It did all its steps.
    Finished {
        /// The loss of the last step.
        loss: f64,
    },
    /// It stopped with an error.
    Failed {
        /// The step it reached.
        step: u64,
        /// The code of the error.
        code: String,
        /// The message of the worker, as it wrote it.
        message: String,
    },
    /// It was stopped on request.
    Cancelled,
}

/// How long the rest of a run takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eta {
    /// All steps are done.
    Done,
    /// About this many milliseconds; never 0 while steps are left.
    Left(u64),
    /// No step came for longer than usual: the time left is not known.
    Stalled {
        /// Since when nothing came, in milliseconds.
        quiet_ms: u64,
    },
    /// Not known yet: no total, too few steps, or not running.
    Unknown,
}

/// A run as the area shows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LiveRun {
    run_id: Option<String>,
    device: Option<String>,
    curve: Curve,
    pairs: Option<PairMeasures>,
    recent: VecDeque<f64>,
    pace: VecDeque<(u64, u64)>,
    learning_rate: Option<f64>,
    /// The first step and its loss.
    first_loss: Option<(u64, f64)>,
    last_step: u64,
    last_loss: Option<f64>,
    started_at: Option<u64>,
    end: Option<End>,
    checkpoint: Option<u64>,
    torn_tail: bool,
    heard_ms: Option<u64>,
    total_steps: Option<u64>,
    /// A job connected to the run again and has not reported an event of it yet.
    awaits_more: bool,
    /// The next start counts, also where the last one stands.
    begins_again: bool,
}

impl LiveRun {
    /// An empty run of `total_steps` steps, if known, whose curve keeps `capacity` marks.
    pub fn new(total_steps: Option<u64>, capacity: usize) -> Self {
        Self {
            curve: Curve::with_capacity(capacity),
            total_steps,
            ..Self::default()
        }
    }

    /// Notes what is known of the run besides its events, once its log was read.
    pub fn read_to_the_end(&mut self, torn_tail: bool, total_steps: Option<u64>) {
        self.torn_tail = torn_tail;
        self.total_steps = total_steps;
    }

    /// Notes that the job of the run was heard from at `now_ms` without an event (it just
    /// started).
    pub fn heard(&mut self, now_ms: u64) {
        self.heard_ms = Some(now_ms);
    }

    /// Notes whether the job that takes the run over connects to it again on another machine
    /// (`again`). Its first event goes on where the log had ended here, without a new start; an
    /// end this computer had noted meanwhile does not count any more then.
    pub fn taken_over(&mut self, again: bool) {
        self.awaits_more = again;
    }

    /// Notes that the next start is one of its own and no repeated one: a job continues the run,
    /// or its log is read, which holds each start once. A run that stopped without a word, for
    /// example because the computer went off, has no end in its log, and it goes on where its
    /// last start stands if it had saved no checkpoint since.
    pub fn begins_again(&mut self) {
        self.begins_again = true;
    }

    /// Whether a job connected to the run again and has reported no event of it: everything was
    /// here already.
    pub fn awaits_more(&self) -> bool {
        self.awaits_more
    }

    /// Takes in one event, seen at `now_ms` if it comes live. Says whether the view changed.
    ///
    /// An event of another run, a start that repeats the one in force, a step or a
    /// checkpoint the view already has and anything after the end of the run change
    /// nothing. A new start after an end (a resume) goes on from its step and forgets
    /// what came after it. The first event after connecting again
    /// ([`LiveRun::taken_over`]) takes the end back.
    pub fn apply(&mut self, event: &Event, now_ms: Option<u64>) -> bool {
        if now_ms.is_some() {
            self.heard_ms = now_ms;
        }
        let goes_on = std::mem::take(&mut self.awaits_more);
        if goes_on && !matches!(event, Event::Started { .. }) {
            self.end = None;
            self.torn_tail = false;
        }
        match event {
            Event::Started {
                run_id,
                step,
                device,
                ..
            } => {
                if self.run_id.as_ref().is_some_and(|known| known != run_id) {
                    return false;
                }
                let begins_again = std::mem::take(&mut self.begins_again);
                if !begins_again && self.end.is_none() && self.started_at == Some(*step) {
                    return false;
                }
                self.run_id = Some(run_id.clone());
                self.device = Some(device.clone());
                self.curve.keep_until(*step);
                if let Some(pairs) = &mut self.pairs {
                    pairs.keep_until(*step);
                }
                self.recent.clear();
                self.pace.clear();
                self.learning_rate = None;
                self.first_loss = self.first_loss.filter(|(first, _)| first <= step);
                self.last_loss = None;
                self.last_step = *step;
                self.started_at = Some(*step);
                self.end = None;
                self.torn_tail = false;
                self.checkpoint = self.checkpoint.filter(|saved| saved <= step);
                true
            }
            _ if self.end.is_some() => false,
            Event::Step {
                step,
                loss,
                learning_rate,
            } => {
                if !self.curve.push(*step, *loss) {
                    return false;
                }
                self.recent.push_back(*loss);
                if self.recent.len() > 2 * TREND_WINDOW {
                    self.recent.pop_front();
                }
                if let Some(now) = now_ms {
                    let last = self.pace.back().map(|(_, at)| *at);
                    if last.is_some_and(|at| now.saturating_sub(at) > LONGEST_STEP_MS) {
                        // The pace before the gap and the gap itself say nothing about now.
                        self.pace.clear();
                    }
                    self.pace.push_back((*step, now));
                    if self.pace.len() > PACE_STEPS {
                        self.pace.pop_front();
                    }
                }
                self.learning_rate = Some(*learning_rate);
                self.first_loss.get_or_insert((*step, *loss));
                self.last_loss = Some(*loss);
                self.last_step = self.last_step.max(*step);
                true
            }
            Event::Checkpoint { step, .. } => {
                if self.checkpoint.is_some_and(|saved| *step <= saved) {
                    return false;
                }
                self.checkpoint = Some(*step);
                self.last_step = self.last_step.max(*step);
                true
            }
            Event::Measures { step, values } => {
                PairMeasures::are_known(values) && self.pairs_mut().take(*step, values)
            }
            // What the model says of the pairs at the start is written: a run on pairs.
            Event::File {
                kind: RunFileKind::PreferenceReference,
                ..
            } => {
                let news = self.pairs.is_none();
                self.pairs_mut().begins();
                news
            }
            Event::Parameters { .. } | Event::File { .. } => false,
            Event::Finished { step, loss } => {
                self.last_step = self.last_step.max(*step);
                self.end = Some(End::Finished { loss: *loss });
                true
            }
            Event::Failed {
                step,
                code,
                message,
            } => {
                self.last_step = self.last_step.max(*step);
                self.end = Some(End::Failed {
                    step: *step,
                    code: code.clone(),
                    message: message.clone(),
                });
                true
            }
            Event::Cancelled { step } => {
                self.last_step = self.last_step.max(*step);
                self.end = Some(End::Cancelled);
                true
            }
        }
    }

    /// The measures of a run on pairs; from now on the run is one.
    fn pairs_mut(&mut self) -> &mut PairMeasures {
        let capacity = self.curve.capacity();
        self.pairs
            .get_or_insert_with(|| PairMeasures::with_capacity(capacity))
    }

    /// The device, as the engine names it.
    pub fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    /// The curve of the loss.
    pub fn curve(&self) -> &Curve {
        &self.curve
    }

    /// What was measured on preference pairs; none if the run learns in another way, or if
    /// nothing says so yet.
    pub fn pairs(&self) -> Option<&PairMeasures> {
        self.pairs.as_ref()
    }

    /// The learning rate of the last step.
    pub fn learning_rate(&self) -> Option<f64> {
        self.learning_rate
    }

    /// The number of steps done.
    pub fn last_step(&self) -> u64 {
        self.last_step
    }

    /// The loss of the first step, finite or not.
    pub fn first_loss(&self) -> Option<f64> {
        self.first_loss.map(|(_, loss)| loss)
    }

    /// The loss of the last step, finite or not.
    pub fn last_loss(&self) -> Option<f64> {
        self.last_loss
    }

    /// How the run ended, if it did.
    pub fn end(&self) -> Option<&End> {
        self.end.as_ref()
    }

    /// The step of the last checkpoint.
    pub fn checkpoint(&self) -> Option<u64> {
        self.checkpoint
    }

    /// Whether the end of its log was cut off.
    pub fn torn_tail(&self) -> bool {
        self.torn_tail
    }

    /// The number of steps in all, if known.
    pub fn total_steps(&self) -> Option<u64> {
        self.total_steps
    }

    /// The share of the steps done, from 0 to 1, if the total is known.
    pub fn progress(&self) -> Option<f32> {
        let total = self.total_steps.filter(|total| *total > 0)?;
        Some((self.last_step as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }

    /// Which way the loss goes: the mean of the last [`TREND_WINDOW`] finite losses against
    /// as many before (half each when there are fewer). A last loss that is not finite has
    /// no direction; `None` with fewer than two finite losses.
    pub fn trend(&self) -> Option<Trend> {
        if let Some(kind) = self.last_loss.and_then(NotFinite::of) {
            return Some(Trend::NotFinite(kind));
        }
        let finite: Vec<f64> = self
            .recent
            .iter()
            .copied()
            .filter(|loss| loss.is_finite())
            .collect();
        let (earlier, recent) = last_two(&finite, (finite.len() / 2).min(TREND_WINDOW))?;
        loss_trend(earlier, recent).map(Trend::from)
    }

    /// Which way the loss went at the end of the whole run: its last fifth against the fifth
    /// before, by their means. The few last steps [`trend`](Self::trend) looks at tell where a
    /// run is going that goes on; what may help next has to rest on more. Beside the whole fall
    /// of the loss a very small one is none ([`loss_trend_at_end`]). A last loss that is not
    /// finite has no direction; `None` with fewer than two finite losses.
    pub fn ended(&self) -> Option<Trend> {
        if let Some(kind) = self.last_loss.and_then(NotFinite::of) {
            return Some(Trend::NotFinite(kind));
        }
        let losses = self.curve.losses();
        let least = (losses.len() / 2).min(TREND_WINDOW);
        let (earlier, recent) = last_two(&losses, (losses.len() / END_SHARE).max(least))?;
        loss_trend_at_end(self.first_loss()?, earlier, recent).map(Trend::from)
    }

    /// The usual time between two steps, in milliseconds, from the steps seen live.
    fn step_ms(&self) -> Option<f64> {
        let (first_step, first_ms) = *self.pace.front()?;
        let (last_step, last_ms) = *self.pace.back()?;
        let steps = last_step
            .checked_sub(first_step)
            .filter(|steps| *steps > 0)?;
        let elapsed = last_ms.checked_sub(first_ms)?;
        Some(elapsed as f64 / steps as f64)
    }

    /// How long the rest takes at the pace of the last steps, while the run is going.
    ///
    /// The time since the last step counts off at most one step, so the estimate never
    /// runs down to 0 while steps are left; once the next step is overdue (`timing`) the
    /// time left is [`Eta::Stalled`], not a number.
    pub fn eta(&self, now_ms: u64, timing: &Timing) -> Eta {
        if self.end.is_some() {
            return Eta::Unknown;
        }
        let Some(total) = self.total_steps else {
            return Eta::Unknown;
        };
        if self.last_step >= total {
            return Eta::Done;
        }
        let (Some(step_ms), Some((_, last_ms))) = (self.step_ms(), self.pace.back().copied())
        else {
            return Eta::Unknown;
        };
        let quiet_ms = now_ms.saturating_sub(last_ms);
        let overdue = (step_ms * timing.stall_factor as f64).max(timing.stall_least_ms as f64);
        if quiet_ms as f64 > overdue {
            return Eta::Stalled { quiet_ms };
        }
        let left = (total - self.last_step) as f64 * step_ms - (quiet_ms as f64).min(step_ms);
        Eta::Left(left.max(1.0).ceil() as u64)
    }

    /// How long the job of the run has been silent, if longer than `timing` allows.
    pub fn silent_for(&self, now_ms: u64, timing: &Timing) -> Option<u64> {
        if self.end.is_some() {
            return None;
        }
        let quiet = now_ms.saturating_sub(self.heard_ms?);
        (quiet > timing.silent_ms).then_some(quiet)
    }

    /// When the window should look again without an event, to notice a stall or silence and,
    /// after that, to say how long it lasts: milliseconds from `now_ms`, never 0.
    pub fn next_check_ms(&self, now_ms: u64, timing: &Timing) -> Option<u64> {
        if self.end.is_some() {
            return None;
        }
        // Each of the two is looked at for itself: a stall comes first and silence later.
        let next = |since: u64, allowed: u64| {
            let due = since.saturating_add(allowed).saturating_add(1);
            if due > now_ms {
                return due - now_ms;
            }
            // The time it lasts is written in whole minutes.
            MINUTE_MS - now_ms.saturating_sub(since) % MINUTE_MS
        };
        let silent = next(self.heard_ms?, timing.silent_ms);
        let stall = self
            .step_ms()
            .zip(self.pace.back())
            .map(|(step_ms, (_, at))| {
                let usual = step_ms * timing.stall_factor as f64;
                next(*at, usual.max(timing.stall_least_ms as f64) as u64)
            });
        Some(stall.map_or(silent, |stall| stall.min(silent)))
    }
}

/// The last `window` of `losses`, after as many before them.
fn last_two(losses: &[f64], window: usize) -> Option<(&[f64], &[f64])> {
    let before = losses.len().checked_sub(2 * window)?;
    Some(losses[before..].split_at(window))
}

#[cfg(test)]
mod tests {
    use super::super::pair_measures::HeldOut;
    use super::*;
    use easylabs_ir::{Measure, SCHEMA_VERSION};

    fn started(run: &str, step: u64) -> Event {
        Event::Started {
            schema_version: SCHEMA_VERSION,
            run_id: run.to_owned(),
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

    #[test]
    fn a_loss_that_is_not_a_number_has_no_direction() {
        let mut run = LiveRun::new(Some(100), 64);
        run.apply(&started("r1", 0), Some(0));
        run.apply(&step(1, 2.0), Some(0));
        run.apply(&step(2, f64::NAN), Some(1_000));
        assert_eq!(run.trend(), Some(Trend::NotFinite(NotFinite::Nan)));
        run.apply(&step(3, 1.0), Some(2_000));
        run.apply(&step(4, 0.5), Some(3_000));
        assert_eq!(run.trend(), Some(Trend::Falling));
    }

    /// The loss of step `n` of a run that has learned: it falls and falls less and less, and goes
    /// up and down by as much from step to step as the batches differ.
    fn learned(n: u32) -> f64 {
        let step = f64::from(n);
        let up_and_down = (step * 12.989_8 + 4.141_4).sin() * 43_758.545_3;
        0.34 + 5.4 * (-step / 18.0).exp() + 0.4 * (-step / 90.0).exp() + 0.02 * up_and_down.fract()
    }

    fn run_of(losses: impl IntoIterator<Item = f64>) -> LiveRun {
        let mut run = LiveRun::new(None, 4096);
        run.apply(&started("r1", 0), None);
        for (at, loss) in (1..).zip(losses) {
            run.apply(&step(at, loss), None);
        }
        run
    }

    /// The first model a person trains must not be told that its loss rose at the end when it
    /// only went up and down with the batches, nor that it was still falling when its curve
    /// looks flat.
    #[test]
    fn the_end_of_a_run_is_judged_by_more_than_its_last_steps() {
        for steps in [290, 300, 310, 320, 330] {
            let run = run_of((1..=steps).map(learned));
            assert_eq!(run.ended(), Some(Trend::Flat), "{steps} steps");
        }
        // The same run with few steps ends on its way down.
        for steps in [50, 60, 70] {
            let run = run_of((1..=steps).map(learned));
            assert_eq!(run.ended(), Some(Trend::Falling), "{steps} steps");
        }
        let level = run_of((1_000..1_400).map(learned));
        assert_eq!(level.ended(), Some(Trend::Flat));
        let rising = (1..=300).map(|n| learned(n) + 0.004 * f64::from(n.max(250) - 250));
        assert_eq!(run_of(rising).ended(), Some(Trend::Rising));
    }

    #[test]
    fn the_end_of_a_short_run_and_of_one_without_numbers() {
        assert_eq!(run_of([]).ended(), None);
        assert_eq!(run_of([2.0]).ended(), None);
        assert_eq!(run_of([2.0, 1.0]).ended(), Some(Trend::Falling));
        assert_eq!(run_of([1.0, 1.0, 2.0]).ended(), Some(Trend::Rising));
        let lost = run_of([2.0, 1.0, f64::NAN]).ended();
        assert_eq!(lost, Some(Trend::NotFinite(NotFinite::Nan)));
    }

    #[test]
    fn a_stalled_run_has_no_time_left_instead_of_zero() {
        let timing = Timing::default();
        let mut run = LiveRun::new(Some(100), 64);
        run.apply(&started("r1", 0), Some(0));
        run.apply(&step(1, 2.0), Some(0));
        run.apply(&step(2, 1.0), Some(1_000));
        assert_eq!(run.eta(1_000, &timing), Eta::Left(98_000));
        let Eta::Left(later) = run.eta(10_000, &timing) else {
            panic!("still going")
        };
        assert!(later >= 97_000, "counts off at most one step: {later}");
        assert_eq!(
            run.eta(501_000, &timing),
            Eta::Stalled { quiet_ms: 500_000 }
        );
        assert_eq!(run.silent_for(501_000, &timing), Some(500_000));
    }

    /// Nobody touches the window and the run says nothing: only the looks it asks for itself
    /// draw it again.
    #[test]
    fn silence_after_a_stall_is_noticed_without_anybody_touching_the_window() {
        let timing = Timing::default();
        let mut run = LiveRun::new(Some(100), 64);
        run.apply(&started("r1", 0), Some(0));
        run.apply(&step(1, 2.0), Some(0));
        run.apply(&step(2, 1.0), Some(1_000));
        let mut now = 1_000;
        let mut look = |run: &LiveRun| {
            let wait = run.next_check_ms(now, &timing);
            now += wait.expect("a run that goes on is looked at again");
            now
        };
        let stalled = look(&run);
        assert_eq!(run.eta(stalled, &timing), Eta::Stalled { quiet_ms: 15_001 });
        assert_eq!(run.silent_for(stalled, &timing), None);
        let silent = (0..3)
            .map(|_| look(&run))
            .find_map(|now| run.silent_for(now, &timing));
        assert_eq!(silent, Some(60_001));
        // How long it lasts is said anew every minute.
        let later: Vec<u64> = (0..6).map(|_| look(&run)).collect();
        assert!(later.contains(&(1_000 + 5 * 60_000)), "{later:?}");
        run.apply(&Event::Cancelled { step: 2 }, None);
        assert_eq!(run.next_check_ms(400_000, &timing), None);
    }

    /// The computer slept for eight hours in the middle of a run of 100 steps of a second each.
    #[test]
    fn a_night_the_computer_slept_does_not_count_as_a_slow_step() {
        let timing = Timing::default();
        let mut run = LiveRun::new(Some(100), 64);
        run.apply(&started("r1", 0), Some(0));
        for number in 1..=10 {
            run.apply(&step(number, 1.0), Some(number * 1_000));
        }
        let awake = 8 * 3_600_000;
        run.apply(&step(11, 1.0), Some(awake));
        assert_eq!(run.eta(awake, &timing), Eta::Unknown);
        run.apply(&step(12, 1.0), Some(awake + 1_000));
        assert_eq!(run.eta(awake + 1_000, &timing), Eta::Left(88_000));
    }

    #[test]
    fn the_last_step_never_shows_zero_time_left() {
        let timing = Timing::default();
        let mut run = LiveRun::new(Some(3), 64);
        run.apply(&step(1, 1.0), Some(0));
        run.apply(&step(2, 1.0), Some(1_000));
        assert!(matches!(run.eta(1_999, &timing), Eta::Left(left) if left > 0));
    }

    #[test]
    fn a_repeated_start_does_not_wipe_a_finished_run_and_a_foreign_one_is_ignored() {
        let mut run = LiveRun::new(Some(2), 64);
        run.apply(&started("r1", 0), None);
        run.apply(&step(1, 2.0), None);
        run.apply(&started("r1", 0), None);
        assert_eq!(
            run.curve().steps(),
            Some((1, 1)),
            "a repeated start is ignored"
        );
        run.apply(&step(2, 1.0), None);
        run.apply(&Event::Finished { step: 2, loss: 1.0 }, None);
        assert!(!run.apply(&started("other", 0), None));
        assert_eq!(run.end(), Some(&End::Finished { loss: 1.0 }));
    }

    #[test]
    fn a_run_connected_to_again_goes_on_after_the_end_it_had_here() {
        let mut run = LiveRun::new(Some(10), 64);
        run.apply(&started("r1", 0), None);
        run.apply(&step(1, 2.0), None);
        let failed = Event::Failed {
            step: 1,
            code: "c".to_owned(),
            message: "the disk is full".to_owned(),
        };
        run.apply(&failed, None);
        run.taken_over(true);
        assert!(run.awaits_more());
        assert!(run.end().is_some(), "nothing came yet");
        assert!(run.apply(&step(2, 1.0), None));
        assert!(!run.awaits_more());
        assert_eq!((run.end(), run.last_step()), (None, 2));
        run.apply(&Event::Finished { step: 2, loss: 1.0 }, None);
        assert!(!run.apply(&step(3, 0.5), None), "this end counts");
        // A segment that had not begun here comes with its start.
        run.taken_over(true);
        assert!(run.apply(&started("r1", 0), None));
        assert_eq!((run.end(), run.last_step()), (None, 0));
    }

    #[test]
    fn a_run_is_one_on_pairs_once_its_events_say_so() {
        let held_out = |step, value| Event::Measures {
            step,
            values: vec![Measure {
                name: "held_out_chosen_share".to_owned(),
                value,
            }],
        };
        let mut run = LiveRun::new(Some(10), 64);
        run.apply(&started("r1", 0), None);
        assert_eq!(run.pairs(), None);
        let reference = Event::File {
            step: 0,
            kind: RunFileKind::PreferenceReference,
            file: "reference".to_owned(),
            sha256: "s".to_owned(),
            bytes: 1,
        };
        assert!(run.apply(&reference, None));
        assert!(run.apply(&held_out(0, 0.5), None));
        run.apply(&step(1, 0.7), None);
        run.apply(&step(2, 0.6), None);
        assert!(run.apply(&held_out(2, 0.75), None));
        let measured = |now| HeldOut::Measured {
            before: Some(0.5),
            now,
        };
        let seen = |run: &LiveRun| run.pairs().map(PairMeasures::held_out);
        assert_eq!(seen(&run), Some(measured(Some((2, 0.75)))));
        // It begins once more: what it measured before its first step stays.
        run.apply(&Event::Cancelled { step: 2 }, None);
        run.apply(&started("r1", 0), None);
        assert_eq!(seen(&run), Some(measured(None)));
        // Other numbers in a log do not make a run one on pairs.
        let mut other = LiveRun::new(Some(10), 64);
        let values = vec![Measure {
            name: "something_else".to_owned(),
            value: 1.0,
        }];
        assert!(!other.apply(&Event::Measures { step: 1, values }, None));
        assert_eq!(other.pairs(), None);
    }

    #[test]
    fn a_resume_goes_on_from_its_checkpoint() {
        let mut run = LiveRun::new(Some(10), 64);
        run.apply(&started("r1", 0), None);
        for number in 1..=5 {
            run.apply(&step(number, 1.0), None);
        }
        run.apply(
            &Event::Checkpoint {
                step: 4,
                file: "c".to_owned(),
                sha256: "s".to_owned(),
            },
            None,
        );
        run.apply(&Event::Cancelled { step: 5 }, None);
        run.apply(&started("r1", 4), None);
        assert_eq!(run.end(), None);
        assert_eq!(run.curve().steps(), Some((1, 4)));
        assert_eq!(run.last_step(), 4);
        assert_eq!(run.checkpoint(), Some(4));
        assert!(run.apply(&step(5, 0.9), None));
    }
}
