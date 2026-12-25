//! What the screen shows of one run: its curve, its state and what can be done with it.

use crate::{Arg, Clock, Msg};
use easylabs_ir::{Event, EventLog, RunStatus};
use std::borrow::Cow;

/// How many of the last steps the trend compares with the same number of steps before.
pub const TREND_WINDOW: usize = 10;

/// How much the mean loss may differ between the two windows, as a share of the earlier
/// mean, and still count as "about the same".
pub const TREND_TOLERANCE: f64 = 0.01;

/// How many steps each side needs before the ups and downs from step to step can be told.
const NOISE_STEPS: usize = 5;

/// How many times as far as those ups and downs move a mean the loss has to go before that
/// counts as a direction.
const NOISE_FACTOR: f64 = 3.0;

/// How many times the time of one step may pass without a new step before the estimate of
/// the time left is given up.
pub const STALL_STEPS: f64 = 10.0;

/// The least time without a new step, in milliseconds, before the estimate of the time left
/// is given up, so that a short pause of a fast run does not hide it.
pub const STALL_MIN_MS: f64 = 2_000.0;

/// The most digits after the decimal separator that a loss is written with.
const MOST_DECIMALS: i32 = 8;

/// Which way the loss is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trend {
    /// The loss of the last steps is lower than before.
    Falling,
    /// The loss of the last steps is higher than before.
    Rising,
    /// About the same.
    Flat,
}

/// Which way the loss went from the steps `earlier` to the steps `recent`, by their means.
///
/// A difference of up to [`TREND_TOLERANCE`] of the earlier mean is [`Flat`](Trend::Flat).
/// Every step learns from another batch, so the loss goes up and down from step to step; a
/// difference that this alone may bring about is `Flat` as well. `None` without steps on both
/// sides, and when a mean is not a finite number: such a loss has no direction.
pub fn loss_trend(earlier: &[f64], recent: &[f64]) -> Option<Trend> {
    if earlier.is_empty() || recent.is_empty() {
        return None;
    }
    let before = mean(earlier);
    let change = mean(recent) - before;
    if !change.is_finite() {
        return None;
    }
    let noise = NOISE_FACTOR * (mean_error(earlier) + mean_error(recent)).sqrt();
    let least = noise.max(TREND_TOLERANCE * before.abs());
    Some(if change.abs() <= least {
        Trend::Flat
    } else if change < 0.0 {
        Trend::Falling
    } else {
        Trend::Rising
    })
}

/// Which way the loss went at the end of a whole run that began at the loss `first`: from the
/// steps `earlier` to the steps `recent`, as [`loss_trend`] tells.
///
/// After a long way down a loss creeps on for a long time. A fall of less than
/// [`TREND_TOLERANCE`] of the whole way is [`Flat`](Trend::Flat): the curve looks so, and more
/// steps bring little.
pub fn loss_trend_at_end(first: f64, earlier: &[f64], recent: &[f64]) -> Option<Trend> {
    let trend = loss_trend(earlier, recent)?;
    let end = mean(recent);
    let creeps = mean(earlier) - end < TREND_TOLERANCE * (first - end);
    Some(match trend {
        Trend::Falling if creeps => Trend::Flat,
        other => other,
    })
}

fn mean(losses: &[f64]) -> f64 {
    losses.iter().sum::<f64>() / losses.len() as f64
}

/// The square of how far the mean of `losses` may be off because the loss goes up and down from
/// step to step. The differences between neighbours show that, whichever way the loss goes as a
/// whole. 0 with too few steps to tell.
fn mean_error(losses: &[f64]) -> f64 {
    if losses.len() < NOISE_STEPS {
        return 0.0;
    }
    let differences = losses.windows(2).map(|pair| match pair {
        [one, next] => (next - one).powi(2),
        _ => 0.0,
    });
    let spread = differences.sum::<f64>() / (2 * (losses.len() - 1)) as f64;
    spread / losses.len() as f64
}

/// A checkpoint of the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointRef {
    /// The number of steps the checkpoint holds.
    pub step: u64,
    /// The path inside the run folder, written with `/`.
    pub file: String,
    /// The SHA-256 checksum of the file.
    pub sha256: String,
}

/// Why a run stopped with an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunFailure {
    /// The number of steps done before the error.
    pub step: u64,
    /// The stable code of the error.
    pub code: String,
    /// The message of the error, as the worker wrote it.
    pub message: String,
}

/// The step and the time of the first and the last step seen with a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pace {
    first: (u64, u64),
    last: (u64, u64),
}

/// A run as the window shows it, built from its event log or from the events as they come.
///
/// Reading and applying give the same view. A resumed run (a new start in the log)
/// replaces what came after its checkpoint, so the curve shows the run as it went on, not
/// the steps that were thrown away. Two views are equal when they show the same.
#[derive(Debug, Clone)]
pub struct RunView {
    run_id: Option<String>,
    device: Option<String>,
    points: Vec<(u64, f64)>,
    learning_rate: Option<f64>,
    status: RunStatus,
    torn_tail: bool,
    last_step: u64,
    final_loss: Option<f64>,
    checkpoints: Vec<CheckpointRef>,
    failure: Option<RunFailure>,
    total_steps: Option<u64>,
    pace: Option<Pace>,
    /// Every event taken in that was no repeat, as its fingerprint, in order: what a repeat
    /// is compared with.
    received: Received,
    /// Where in `received` the newest start that was taken in stands: lines from there on
    /// belong to the newest part of the run, which is all a feed repeats.
    newest_start: usize,
    /// A repeat under way.
    repeat: Option<Repeat>,
}

impl PartialEq for RunView {
    /// What the view shows; what it keeps to find repeats does not count.
    fn eq(&self, other: &Self) -> bool {
        self.run_id == other.run_id
            && self.device == other.device
            && self.points.len() == other.points.len()
            && self
                .points
                .iter()
                .zip(&other.points)
                .all(|(a, b)| a.0 == b.0 && a.1.to_bits() == b.1.to_bits())
            && self.learning_rate.map(f64::to_bits) == other.learning_rate.map(f64::to_bits)
            && self.status() == other.status()
            && self.restart() == other.restart()
            && self.torn_tail == other.torn_tail
            && self.last_step == other.last_step
            && self.final_loss.map(f64::to_bits) == other.final_loss.map(f64::to_bits)
            && self.checkpoints == other.checkpoints
            && self.failure == other.failure
            && self.total_steps == other.total_steps
            && self.pace == other.pace
    }
}

/// Whether an event may begin a repeat: a start, a step or a checkpoint. An end never does
/// (nothing may follow it to tell).
fn may_begin_repeat(event: &Event) -> bool {
    !event.is_final()
}

/// A repeat of events the view has: where in `received` it may go on, and the events held
/// back while it lasts.
#[derive(Debug, Clone, PartialEq)]
struct Repeat {
    next: Vec<usize>,
    held: Vec<Held>,
    /// Whether the first event held was a start after the run was cancelled or failed.
    went_on: bool,
    /// How many of the first events held followed the newest part (from the newest start
    /// on): a feed repeats lines of the newest part, a reader may read older ones again.
    of_newest: usize,
    /// The pace of the steps held since the last start or end held, as
    /// [`RunView::apply_timed`] saw them come: the pace of the run if they were new.
    pace: Option<Pace>,
}

/// An event held back while a repeat lasts, kept small: a step, which is most of what a
/// long repeat holds, in 32 bytes; any other event in a box.
#[derive(Debug, Clone, PartialEq)]
enum Held {
    Step {
        step: u64,
        loss: f64,
        learning_rate: f64,
    },
    Other(Box<Event>),
}

impl Held {
    fn of(event: &Event) -> Self {
        match *event {
            Event::Step {
                step,
                loss,
                learning_rate,
            } => Self::Step {
                step,
                loss,
                learning_rate,
            },
            _ => Self::Other(Box::new(event.clone())),
        }
    }

    /// The event again; a step is made anew, which allocates nothing.
    fn event(&self) -> Cow<'_, Event> {
        match self {
            Self::Step {
                step,
                loss,
                learning_rate,
            } => Cow::Owned(Event::Step {
                step: *step,
                loss: *loss,
                learning_rate: *learning_rate,
            }),
            Self::Other(event) => Cow::Borrowed(event),
        }
    }

    fn is_start(&self) -> bool {
        matches!(self, Self::Other(event) if matches!(**event, Event::Started { .. }))
    }

    fn is_final(&self) -> bool {
        matches!(self, Self::Other(event) if event.is_final())
    }

    fn step(&self) -> u64 {
        match self {
            Self::Step { step, .. } => *step,
            Self::Other(event) => event.step(),
        }
    }
}

/// A run that was cancelled or failed and goes again while its new start is held back: the
/// newest step it has reached, and the pace of its steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Restart {
    at: u64,
    pace: Option<Pace>,
}

impl Pace {
    /// The pace with one more step seen at a time.
    fn with(pace: Option<Self>, seen: (u64, u64)) -> Self {
        match pace {
            Some(pace) => Self { last: seen, ..pace },
            None => Self {
                first: seen,
                last: seen,
            },
        }
    }

    /// The pace of `earlier` steps, then of `later` ones.
    fn joined(earlier: Option<Self>, later: Option<Self>) -> Option<Self> {
        match (earlier, later) {
            (Some(earlier), Some(later)) => Some(Self {
                first: earlier.first,
                last: later.last,
            }),
            (earlier, later) => later.or(earlier),
        }
    }
}

/// Marks a free slot in [`Received::newest`] and an event without an equal one before it in
/// [`Received::earlier`].
const NONE: u32 = u32::MAX;

/// The events a run view has taken in, by their [`fingerprint`] in order, and an index to
/// find the earlier events equal to a new one: what repeats are found with.
///
/// Memory: 8 bytes for the fingerprint and 4 for the link to the previous equal event, per
/// event; and per distinct start, step or checkpoint one slot of 4 bytes in a table that is
/// kept between a quarter and half full, so 8 to 16 bytes. At most 28 bytes per event in
/// use, at most 40 bytes per event with the room the vectors keep to grow (they double).
/// The vectors grow by doubling, so taking in an event allocates nothing most of the time:
/// a run of `n` events allocates about `3 log2 n` times, not once per event. Events after
/// the first [`NONE`] ones (more than four billion) are kept, but no repeat of them is
/// found.
#[derive(Debug, Clone, Default)]
struct Received {
    prints: Vec<u64>,
    /// For each event, where in `prints` the previous event with the same fingerprint
    /// stands, or [`NONE`].
    earlier: Vec<u32>,
    /// An open table: for each distinct fingerprint of a start, step or checkpoint, where
    /// in `prints` the newest such event stands; [`NONE`] marks a free slot. Its length is
    /// zero or a power of two.
    newest: Vec<u32>,
    /// How many slots of `newest` are taken.
    taken: usize,
}

impl Received {
    fn len(&self) -> usize {
        self.prints.len()
    }

    fn get(&self, at: usize) -> Option<u64> {
        self.prints.get(at).copied()
    }

    /// Keeps the fingerprint of one more event; `findable` says whether a repeat may begin
    /// with it.
    fn push(&mut self, print: u64, findable: bool) {
        let at = u32::try_from(self.prints.len())
            .ok()
            .filter(|at| *at != NONE && findable);
        self.prints.push(print);
        let Some(at) = at else {
            self.earlier.push(NONE);
            return;
        };
        if (self.taken + 1) * 2 > self.newest.len() {
            self.grow();
        }
        let slot = self.slot(print);
        let before = self.newest[slot];
        if before == NONE {
            self.taken += 1;
        }
        self.earlier.push(before);
        self.newest[slot] = at;
    }

    /// Where every earlier event with this fingerprint stands, newest first.
    fn equal_to(&self, print: u64) -> impl Iterator<Item = usize> + '_ {
        let newest = if self.newest.is_empty() {
            NONE
        } else {
            self.newest[self.slot(print)]
        };
        std::iter::successors((newest != NONE).then_some(newest), |at| {
            let before = self.earlier[*at as usize];
            (before != NONE).then_some(before)
        })
        .map(|at| at as usize)
    }

    /// The slot of `newest` that holds `print`, or the free slot where it belongs. The
    /// table is never full, so the search ends.
    fn slot(&self, print: u64) -> usize {
        let mask = self.newest.len() - 1;
        // The fingerprint is a hash already: its low bits choose the slot.
        let mut slot = print as usize & mask;
        loop {
            let at = self.newest[slot];
            if at == NONE || self.prints[at as usize] == print {
                return slot;
            }
            slot = (slot + 1) & mask;
        }
    }

    /// Doubles the table and puts every taken slot in again.
    fn grow(&mut self) {
        let size = (self.newest.len() * 2).max(16);
        let old = std::mem::replace(&mut self.newest, vec![NONE; size]);
        for at in old.into_iter().filter(|at| *at != NONE) {
            let slot = self.slot(self.prints[at as usize]);
            self.newest[slot] = at;
        }
    }
}

/// A fingerprint of a line of a log: two events are the same line when their fingerprints
/// are equal. Numbers count bit for bit, so that a step with a loss that is not a number
/// equals itself. Kept instead of the event, so that the view holds a few bytes per event
/// to find repeats, not the event itself.
fn fingerprint(event: &Event) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    match event {
        Event::Started {
            schema_version,
            run_id,
            step,
            device,
            inputs_sha256,
        } => (0_u8, schema_version, run_id, step, device, inputs_sha256).hash(&mut hasher),
        Event::Step {
            step,
            loss,
            learning_rate,
        } => (1_u8, step, loss.to_bits(), learning_rate.to_bits()).hash(&mut hasher),
        Event::Checkpoint { step, file, sha256 } => (2_u8, step, file, sha256).hash(&mut hasher),
        Event::Finished { step, loss } => (3_u8, step, loss.to_bits()).hash(&mut hasher),
        Event::Failed {
            step,
            code,
            message,
        } => (4_u8, step, code, message).hash(&mut hasher),
        Event::Cancelled { step } => (5_u8, step).hash(&mut hasher),
        Event::Parameters {
            step,
            trainable,
            frozen,
        } => (6_u8, step, trainable, frozen).hash(&mut hasher),
        Event::Measures { step, values } => {
            (7_u8, step, values.len()).hash(&mut hasher);
            for measure in values {
                (&measure.name, measure.value.to_bits()).hash(&mut hasher);
            }
        }
        Event::File {
            step,
            kind,
            file,
            sha256,
            bytes,
        } => (8_u8, step, kind, file, sha256, bytes).hash(&mut hasher),
    }
    hasher.finish()
}

impl Default for RunView {
    fn default() -> Self {
        Self {
            run_id: None,
            device: None,
            points: Vec::new(),
            learning_rate: None,
            status: RunStatus::Incomplete,
            torn_tail: false,
            last_step: 0,
            final_loss: None,
            checkpoints: Vec::new(),
            failure: None,
            total_steps: None,
            pace: None,
            received: Received::default(),
            newest_start: 0,
            repeat: None,
        }
    }
}

impl RunView {
    /// The view of a log that was read as a whole. A log that was torn off is
    /// [`Incomplete`](RunStatus::Incomplete), like one that has no end yet.
    pub fn from_log(log: &EventLog) -> Self {
        let mut view = Self::default();
        // A log holds no repeats: a start in it that equals an earlier one is a resume.
        for event in &log.events {
            view.take_in(event);
        }
        view.torn_tail = log.torn_tail;
        view.status = log.status();
        view
    }

    /// The same view knowing how many steps the run has in all, for [`eta_ms`](Self::eta_ms)
    /// and [`run_summary_text`].
    #[must_use]
    pub fn with_total_steps(mut self, total_steps: u64) -> Self {
        self.total_steps = Some(total_steps);
        self
    }

    /// Takes in one more event. Says whether the view changed.
    ///
    /// Events the view has taken in already change nothing, wherever their repeat begins,
    /// so a log that was read and a feed that repeats lines of it can be put together. A
    /// start, step or checkpoint that the view has seen before begins a repeat: what follows
    /// is compared with what followed then, and while it is the same, nothing changes. A
    /// repeat that reaches the newest event ends, and the run goes on. A repeat that meets
    /// an event that differs ends too. A repeat that stops early is a feed that repeats
    /// lines of the newest part (from the newest start on): of what it held back, only the
    /// events held while it followed the newest part may be a repeat; what followed older
    /// parts alone after them is taken in again as if it came now. One rule says whether
    /// the events held along the newest part were new after all (a resume from the same
    /// checkpoint, whose first steps were the same), judged by the event that came next:
    ///
    /// - what was held was new if one of its events goes on from the run as it is shown (a
    ///   step beyond every step seen, a checkpoint or an end at the newest step or beyond),
    ///   or if it began with a start after the run was cancelled or failed (a feed repeats
    ///   the lines of its job up to the end, so after the end a start is a new part);
    /// - otherwise, a start that differs ends the repeat, and what was held was a repeat;
    /// - after a run that was cancelled or failed, what was held was new: such a run only
    ///   goes on with a new start;
    /// - an event that goes on from the run as it is shown means that what was held was a
    ///   repeat (also when steps in between were skipped);
    /// - any other event goes on from what was held, which was new.
    ///
    /// A repeat of lines of a part that was thrown away (before a resume), which stops
    /// before the newest line and whose lines go beyond the steps shown now, cannot be told
    /// from new lines by content: events carry no line number. Nor can a repeat of lines
    /// that are held back themselves (a resume with the same first steps) that stops early.
    /// Telling these apart needs the line number of each event from the core.
    ///
    /// While a start is held after a run that was cancelled or failed, the run counts as
    /// going ([`status`](Self::status)): it is running again or being read again, never
    /// still over. The curve and the checkpoints stay as they were until the rule decides.
    ///
    /// An event the view already has (a step it has seen, a checkpoint it knows, an end
    /// with fewer steps than the view has seen) changes nothing. After a final event only a
    /// new start changes the view; a run that finished is never started again (the core
    /// does not resume it), so a start after its end is a line read twice and changes
    /// nothing. A start of another run than the one the view shows changes nothing either.
    pub fn apply(&mut self, event: &Event) -> bool {
        let print = fingerprint(event);
        if let Some(repeat) = &mut self.repeat {
            let newest_start = self.newest_start;
            // Where a way through `received` began that is still open after `taken` events.
            let of_newest = |ways: &[usize], taken: usize| {
                ways.iter().any(|after| after - taken >= newest_start)
            };
            let next: Vec<usize> = repeat
                .next
                .iter()
                .copied()
                .filter(|at| self.received.get(*at) == Some(print))
                .map(|at| at + 1)
                .collect();
            if !next.is_empty() {
                if of_newest(&next, repeat.held.len() + 1) {
                    repeat.of_newest = repeat.held.len() + 1;
                }
                repeat.next = next;
                repeat.held.push(Held::of(event));
                return false;
            }
            let caught_up = repeat.next.contains(&self.received.len());
            let held = std::mem::take(&mut repeat.held);
            let went_on = repeat.went_on;
            let followed_newest = repeat.of_newest;
            let held_pace = repeat.pace;
            self.repeat = None;
            let mut changed = false;
            if caught_up {
                // Lines read twice up to the newest one: nothing is new.
                return self.apply(event);
            }
            // Only the events held while the repeat followed the newest part may repeat
            // it; what followed older parts alone after that is new, unless it repeats
            // the newest part itself (a resume that brought the same lines again).
            let (along_newest, after) = held.split_at(followed_newest);
            let first_after = after.first().map_or(Cow::Borrowed(event), Held::event);
            let new =
                along_newest.is_empty() || self.held_was_new(&first_after, along_newest, went_on);
            if new {
                for earlier in &held {
                    changed |= self.take_in(&earlier.event());
                }
                // The steps held came when they were held, not now: their pace counts. A
                // start held has begun the pace again already.
                self.pace = Pace::joined(self.pace, held_pace);
            } else {
                for earlier in after {
                    changed |= self.apply(&earlier.event());
                }
            }
            return self.apply(event) | changed;
        }
        if may_begin_repeat(event) {
            let next: Vec<usize> = self.received.equal_to(print).map(|at| at + 1).collect();
            if !next.is_empty() {
                // A start after a run that was cancelled or failed opens a new part: such a
                // run only goes on with a new start.
                let went_on = self.ended_open() && matches!(event, Event::Started { .. });
                let newest_start = self.newest_start;
                let of_newest = usize::from(next.iter().any(|after| *after > newest_start));
                self.repeat = Some(Repeat {
                    next,
                    held: vec![Held::of(event)],
                    went_on,
                    of_newest,
                    pace: None,
                });
                return false;
            }
        }
        self.take_in(event)
    }

    /// Whether events are held back because they may repeat what the view has
    /// ([`apply`](Self::apply)): the next event decides.
    pub fn holds_back(&self) -> bool {
        self.repeat.is_some()
    }

    /// Whether what a repeat held back was new, now that `event` differs from what followed
    /// it before; `went_on` says whether the first event held was a start after the run was
    /// cancelled or failed. See [`apply`](Self::apply).
    fn held_was_new(&self, event: &Event, held: &[Held], went_on: bool) -> bool {
        if went_on || held.iter().any(|earlier| self.goes_on(&earlier.event())) {
            return true;
        }
        if matches!(event, Event::Started { .. }) {
            return false;
        }
        if self.ended_open() {
            return true;
        }
        !self.goes_on(event)
    }

    /// Whether `event` goes on from the run as it is shown: a step beyond every step seen,
    /// or anything else but a start at the newest step or beyond, of a run that has not ended.
    fn goes_on(&self, event: &Event) -> bool {
        if self.status != RunStatus::Incomplete {
            return false;
        }
        match event {
            Event::Started { .. } => false,
            Event::Step { step, .. } => *step > self.last_step,
            _ => event.step() >= self.last_step,
        }
    }

    /// Whether the run was cancelled or failed: it may go on with a new start.
    fn ended_open(&self) -> bool {
        matches!(self.status, RunStatus::Cancelled | RunStatus::Failed)
    }

    /// Takes in an event that is no repeat, and keeps it for finding repeats later.
    fn take_in(&mut self, event: &Event) -> bool {
        if event.is_final() && self.status != RunStatus::Incomplete {
            // An end after the end is the same end again: an end is an end, once.
            return false;
        }
        if matches!(event, Event::Started { .. }) {
            self.newest_start = self.received.len();
        }
        self.received
            .push(fingerprint(event), may_begin_repeat(event));
        self.change(event)
    }

    /// What an event that is no repeat changes.
    fn change(&mut self, event: &Event) -> bool {
        if let Event::Started {
            run_id,
            step,
            device,
            ..
        } = event
        {
            let other_run = self.run_id.as_ref().is_some_and(|known| known != run_id);
            if other_run || self.status == RunStatus::Finished {
                return false;
            }
            self.run_id = Some(run_id.clone());
            self.device = Some(device.clone());
            self.points.retain(|(done, _)| done <= step);
            self.checkpoints.retain(|saved| saved.step <= *step);
            self.last_step = *step;
            self.status = RunStatus::Incomplete;
            self.final_loss = None;
            self.failure = None;
            self.pace = None;
            // The learning rate belonged to a step that may have been thrown away; the
            // next step of this start brings the current one.
            self.learning_rate = None;
            self.torn_tail = false;
            return true;
        }
        if self.status != RunStatus::Incomplete {
            return false;
        }
        let final_step = match event {
            Event::Finished { step, .. }
            | Event::Failed { step, .. }
            | Event::Cancelled { step } => Some(*step),
            _ => None,
        };
        if final_step.is_some_and(|step| step < self.last_step) {
            // A run never ends with fewer steps than it took: the end of an earlier part,
            // read twice.
            return false;
        }
        match event {
            Event::Started { .. }
            | Event::Parameters { .. }
            | Event::Measures { .. }
            | Event::File { .. } => false,
            Event::Step {
                step,
                loss,
                learning_rate,
            } => {
                if self.points.last().is_some_and(|(done, _)| step <= done) {
                    return false;
                }
                self.points.push((*step, *loss));
                self.learning_rate = Some(*learning_rate);
                self.last_step = self.last_step.max(*step);
                true
            }
            Event::Checkpoint { step, file, sha256 } => {
                if self
                    .checkpoints
                    .last()
                    .is_some_and(|saved| *step <= saved.step)
                {
                    return false;
                }
                self.checkpoints.push(CheckpointRef {
                    step: *step,
                    file: file.clone(),
                    sha256: sha256.clone(),
                });
                self.last_step = self.last_step.max(*step);
                true
            }
            Event::Finished { step, loss } => {
                self.status = RunStatus::Finished;
                self.last_step = *step;
                self.final_loss = Some(*loss);
                true
            }
            Event::Failed {
                step,
                code,
                message,
            } => {
                self.status = RunStatus::Failed;
                self.last_step = *step;
                self.failure = Some(RunFailure {
                    step: *step,
                    code: code.clone(),
                    message: message.clone(),
                });
                true
            }
            Event::Cancelled { step } => {
                self.status = RunStatus::Cancelled;
                self.last_step = *step;
                true
            }
        }
    }

    /// Takes in one more event and notes when a step arrived, for
    /// [`eta_ms`](Self::eta_ms). Says whether the view changed. A step that is held back
    /// ([`apply`](Self::apply)) is noted as well: if it was new after all, its time counts.
    pub fn apply_timed(&mut self, event: &Event, clock: &dyn Clock) -> bool {
        let changed = self.apply(event);
        // `apply` returns with a repeat under way only when it held `event` back.
        match (&mut self.repeat, event) {
            (Some(repeat), Event::Step { step, .. }) => {
                repeat.pace = Some(Pace::with(repeat.pace, (*step, clock.now_ms())));
            }
            (Some(repeat), Event::Started { .. }) => repeat.pace = None,
            (Some(repeat), _) if event.is_final() => repeat.pace = None,
            (None, Event::Step { step, .. }) if changed => {
                self.pace = Some(Pace::with(self.pace, (*step, clock.now_ms())));
            }
            _ => {}
        }
        changed
    }

    /// A run that was cancelled or failed and goes again, while the start it goes on with
    /// is held back ([`apply`](Self::apply)): from that start on, the events held belong to
    /// it. `None` once what was held has come to an end again: then the run ended as it
    /// had, or its lines were read again up to their end; both show the same.
    fn restart(&self) -> Option<Restart> {
        let repeat = self.repeat.as_ref().filter(|repeat| repeat.went_on)?;
        let part = match repeat.held.iter().rposition(Held::is_final) {
            Some(end) => &repeat.held[end + 1..],
            None => &repeat.held[..],
        };
        if !part.first().is_some_and(Held::is_start) {
            return None;
        }
        Some(Restart {
            at: part.iter().map(Held::step).max().unwrap_or_default(),
            pace: repeat.pace,
        })
    }

    /// The loss of each step, by the number of steps done, in order.
    pub fn points(&self) -> &[(u64, f64)] {
        &self.points
    }

    /// What the events say: a run without a final event is
    /// [`Incomplete`](RunStatus::Incomplete), whether it is still going or its worker
    /// stopped without a word. A run that was cancelled or failed and has a start held back
    /// ([`apply`](Self::apply)) is going again, so it is `Incomplete` too, until what is
    /// held comes to an end again.
    pub fn status(&self) -> RunStatus {
        if self.restart().is_some() {
            RunStatus::Incomplete
        } else {
            self.status
        }
    }

    /// The number of steps done, by the last event.
    pub fn last_step(&self) -> u64 {
        self.last_step
    }

    /// The loss of the last step, if there was one.
    pub fn last_loss(&self) -> Option<f64> {
        self.points.last().map(|(_, loss)| *loss)
    }

    /// The learning rate of the last step, if there was one.
    pub fn learning_rate(&self) -> Option<f64> {
        self.learning_rate
    }

    /// The device the run computes on, as the engine names it.
    pub fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    /// The name of the run, as its log states it.
    pub fn run_id(&self) -> Option<&str> {
        self.run_id.as_deref()
    }

    /// The last checkpoint, if there is one.
    pub fn last_checkpoint(&self) -> Option<&CheckpointRef> {
        self.checkpoints.last()
    }

    /// The number of steps a resume continues from: that of the last checkpoint. `None`
    /// means there is none and a resume starts again from the beginning.
    pub fn resume_step(&self) -> Option<u64> {
        self.last_checkpoint().map(|saved| saved.step)
    }

    /// Why the run stopped, if it stopped with an error.
    pub fn failure(&self) -> Option<&RunFailure> {
        self.failure.as_ref()
    }

    /// Whether the end of the log was cut off in the middle of a line.
    pub fn torn_tail(&self) -> bool {
        self.torn_tail
    }

    /// Whether the log lets the run be continued: every run that has not finished. Whether
    /// a job of the run is running now, and whether its files pass the limits in force, is
    /// not known here: only the core decides that ([`crate::RunSummary::resumable`]).
    pub fn is_resumable(&self) -> bool {
        self.status != RunStatus::Finished
    }

    /// Which way the loss is going, as [`loss_trend`] tells: the last [`TREND_WINDOW`] steps
    /// against as many steps before, or half the curve each when it is shorter. `None` with
    /// fewer than two steps, and when a loss in either window is not a finite number.
    pub fn trend(&self) -> Option<Trend> {
        let count = self.points.len();
        let window = (count / 2).min(TREND_WINDOW);
        let last: Vec<f64> = self.points[count - 2 * window..]
            .iter()
            .map(|(_, loss)| *loss)
            .collect();
        let (earlier, recent) = last.split_at(window);
        loss_trend(earlier, recent)
    }

    /// The share of `total_steps` that is done, from 0 to 1.
    pub fn progress(&self, total_steps: u64) -> f32 {
        if total_steps == 0 {
            return 0.0;
        }
        (self.last_step as f64 / total_steps as f64).clamp(0.0, 1.0) as f32
    }

    /// An estimate of the milliseconds left, from the pace of the steps seen with
    /// [`apply_timed`](Self::apply_timed) since the last start; the time since the last
    /// step counts off. `None` for a run that is not going, without a total, or before two
    /// steps; `Some(0)` once all steps are done. `None` as well while the next step is long
    /// overdue (more than [`STALL_STEPS`] times the time of a step, and at least
    /// [`STALL_MIN_MS`] milliseconds), or when the count-down would reach zero with steps
    /// left: the run may hang, and no estimate is better than a wrong one. A run that was
    /// cancelled or failed and goes again ([`status`](Self::status)) counts from the steps
    /// of its new start, also while they are held back.
    pub fn eta_ms(&self, clock: &dyn Clock) -> Option<u64> {
        let total = self.total_steps?;
        let (last_step, pace) = match self.restart() {
            Some(restart) => (restart.at, restart.pace),
            None if self.status == RunStatus::Incomplete => (self.last_step, self.pace),
            None => return None,
        };
        if last_step >= total {
            return Some(0);
        }
        let pace = pace?;
        let steps = pace.last.0.checked_sub(pace.first.0)?;
        let elapsed = pace.last.1.checked_sub(pace.first.1)?;
        if steps == 0 || elapsed == 0 {
            return None;
        }
        let per_step = elapsed as f64 / steps as f64;
        let left = (total - last_step) as f64 * per_step;
        let since = clock.now_ms().saturating_sub(pace.last.1) as f64;
        let overdue = since > (STALL_STEPS * per_step).max(STALL_MIN_MS);
        if overdue || since >= left {
            return None;
        }
        Some((left - since).ceil() as u64)
    }
}

/// How many digits after the decimal separator give a loss about three significant digits.
fn loss_decimals(loss: f64) -> u8 {
    if loss == 0.0 || !loss.is_finite() {
        return 3;
    }
    let exponent = loss.abs().log10().floor() as i32;
    (2 - exponent).clamp(0, MOST_DECIMALS) as u8
}

fn loss_arg(value: f64) -> Arg {
    Arg::Float {
        value,
        decimals: loss_decimals(value),
    }
}

/// One sentence about a run for people who cannot see its curve: where it is, how the
/// loss stands and which way it goes, or how the run ended. A run that was cancelled or
/// failed and goes again ([`RunView::status`]) says so, and where it is.
pub fn run_summary_text(view: &RunView) -> Msg {
    if let Some(restart) = view.restart() {
        let msg = Msg::new(match view.total_steps {
            Some(_) => "run_summary.again_total",
            None => "run_summary.again",
        })
        .with("step", Arg::Count(restart.at));
        return match view.total_steps {
            Some(total) => msg.with("total", Arg::Count(total)),
            None => msg,
        };
    }
    match view.status() {
        RunStatus::Finished => {
            let loss = view.final_loss.or(view.last_loss()).unwrap_or_default();
            return Msg::new("run_finished")
                .with("count", Arg::Count(view.last_step))
                .with("loss", loss_arg(loss));
        }
        RunStatus::Failed => {
            if let Some(failure) = &view.failure {
                return Msg::new("run_summary.failed")
                    .with("step", Arg::Count(failure.step))
                    .with("code", Arg::Code(failure.code.clone()));
            }
        }
        RunStatus::Cancelled => {
            return Msg::new("run_summary.cancelled").with("step", Arg::Count(view.last_step));
        }
        RunStatus::Incomplete => {}
    }
    let Some(&(step, loss)) = view.points.last() else {
        return Msg::new("run_summary.no_steps");
    };
    let key = match (view.total_steps.is_some(), view.trend()) {
        (true, Some(Trend::Falling)) => "run_summary.step_total_falling",
        (true, Some(Trend::Rising)) => "run_summary.step_total_rising",
        (true, Some(Trend::Flat)) => "run_summary.step_total_flat",
        (true, None) => "run_summary.step_total_single",
        (false, Some(Trend::Falling)) => "run_summary.step_falling",
        (false, Some(Trend::Rising)) => "run_summary.step_rising",
        (false, Some(Trend::Flat)) => "run_summary.step_flat",
        (false, None) => "run_summary.step_single",
    };
    let mut msg = Msg::new(key).with("step", Arg::Count(step));
    if let Some(total) = view.total_steps {
        msg = msg.with("total", Arg::Count(total));
    }
    msg.with("loss", loss_arg(loss))
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::SCHEMA_VERSION;

    const STEPS: u64 = 200_000;

    fn start() -> Event {
        Event::Started {
            schema_version: SCHEMA_VERSION,
            run_id: "run".to_owned(),
            step: 0,
            device: "cpu".to_owned(),
            inputs_sha256: None,
        }
    }

    fn step(number: u64) -> Event {
        Event::Step {
            step: number,
            loss: 1.0 / number as f64,
            learning_rate: 0.1,
        }
    }

    /// The bytes the view keeps to find repeats, with the room its vectors keep to grow.
    fn kept(view: &RunView) -> usize {
        let received = &view.received;
        received.prints.capacity() * size_of::<u64>()
            + received.earlier.capacity() * size_of::<u32>()
            + received.newest.capacity() * size_of::<u32>()
    }

    /// The room of every vector the view grows per event: one changes only by allocating.
    fn rooms(view: &RunView) -> [usize; 4] {
        [
            view.received.prints.capacity(),
            view.received.earlier.capacity(),
            view.received.newest.capacity(),
            view.points.capacity(),
        ]
    }

    #[test]
    fn a_long_run_keeps_a_few_bytes_per_event_and_allocates_by_doubling() {
        let mut view = RunView::default();
        view.apply(&start());
        let mut allocations = 0;
        let mut before = rooms(&view);
        for number in 1..=STEPS {
            assert!(view.apply(&step(number)));
            let now = rooms(&view);
            allocations += now.iter().zip(&before).filter(|(a, b)| a != b).count();
            before = now;
        }
        let events = view.received.len();
        assert_eq!(events as u64, STEPS + 1);
        let bytes = kept(&view);
        assert!(
            bytes <= 40 * events,
            "{bytes} bytes kept for {events} events"
        );
        let doublings = 4 * (usize::BITS - events.leading_zeros()) as usize;
        assert!(
            allocations <= doublings,
            "{allocations} allocations for {events} events, at most {doublings}"
        );
        // What is kept still finds a repeat: the start and the first steps again.
        view.apply(&start());
        view.apply(&step(1));
        assert!(view.holds_back());
        assert_eq!(view.status(), RunStatus::Incomplete);
    }

    #[test]
    fn a_long_restart_holds_its_steps_in_a_few_bytes_each() {
        let mut view = RunView::default();
        view.apply(&start());
        for number in 1..=STEPS {
            view.apply(&step(number));
        }
        view.apply(&Event::Cancelled { step: STEPS });
        view.apply(&start());
        for number in 1..=STEPS {
            assert!(!view.apply(&step(number)), "the same lines are held back");
        }
        let repeat = view.repeat.as_ref().expect("held back");
        assert_eq!(repeat.held.len() as u64, STEPS + 1);
        assert_eq!(size_of::<Held>(), 32, "a step held takes 32 bytes");
        let bytes = repeat.held.capacity() * size_of::<Held>()
            + repeat.next.capacity() * size_of::<usize>();
        assert!(
            bytes <= 64 * repeat.held.len() + 64,
            "{bytes} bytes held for {} events",
            repeat.held.len()
        );
        assert_eq!(view.status(), RunStatus::Incomplete, "it goes again");
        view.apply(&step(STEPS + 1));
        assert!(!view.holds_back());
        assert_eq!(view.last_step(), STEPS + 1);
        assert_eq!(view.points().len() as u64, STEPS + 1);
    }
}
