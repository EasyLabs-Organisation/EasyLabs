//! The curve and the checkpoints belong to the run as its log tells it: a feed that brings
//! the lines of the log, with repeats of earlier lines put in anywhere (from any line, as
//! long or as short as they come, also ones that stop before they reach the newest line),
//! shows after every new line what the log up to that line shows. Logs are made from a
//! fixed seed: runs that are cancelled, fail or stop without a word and are resumed from
//! their last checkpoint, often with the same losses as before (deterministic training).

mod forms_support;

use easylabs_ir::{Event, EventLog, RunStatus};
use easylabs_workbench::RunView;
use forms_support::{checkpoint, started, step};

/// The curve (losses bit for bit), the checkpoints, the state, the last step.
type Shown = (Vec<(u64, u64)>, Option<u64>, RunStatus, u64);

fn shown(view: &RunView) -> Shown {
    (
        view.points()
            .iter()
            .map(|(done, loss)| (*done, loss.to_bits()))
            .collect(),
        view.last_checkpoint().map(|saved| saved.step),
        view.status(),
        view.last_step(),
    )
}

fn of_log(events: &[Event]) -> Shown {
    shown(&RunView::from_log(&EventLog {
        events: events.to_vec(),
        torn_tail: false,
    }))
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x % n
    }
}

/// A log of one run: parts that each start at the last checkpoint and end cancelled,
/// failed, without a word, or (the last part) finished or still going.
fn log(dice: &mut Dice) -> Vec<Event> {
    let mut events = Vec::new();
    let mut from = 0;
    let parts = 1 + dice.below(4);
    for part in 0..parts {
        events.push(started(from));
        let mut last_checkpoint = from;
        // Most parts compute the same losses as before; some do not.
        let shifted = dice.below(3) == 0;
        let steps = 1 + dice.below(5);
        for done in from + 1..=from + steps {
            let loss = if dice.below(12) == 0 {
                f64::NAN
            } else if shifted {
                1.0 / done as f64 + 0.001 * (part + 1) as f64
            } else {
                1.0 / done as f64
            };
            events.push(step(done, loss));
            if dice.below(3) == 0 {
                events.push(checkpoint(done));
                last_checkpoint = done;
            }
        }
        let end = from + steps;
        let last = part + 1 == parts;
        match dice.below(4) {
            0 => events.push(Event::Cancelled { step: end }),
            1 => events.push(Event::Failed {
                step: end,
                code: "EL-TEST-001".to_owned(),
                message: "broke".to_owned(),
            }),
            2 if last => events.push(Event::Finished {
                step: end,
                loss: 0.5,
            }),
            _ => {}
        }
        from = last_checkpoint;
    }
    events
}

#[test]
fn a_feed_with_repeats_anywhere_shows_what_the_log_shows() {
    let mut dice = Dice(0x2545_F491_4F6C_DD1D);
    let mut checked = 0;
    for _ in 0..3_000 {
        let log = log(&mut dice);
        let mut view = RunView::default();
        let mut fed = Vec::new();
        for (index, line) in log.iter().enumerate() {
            // Before a new line, sometimes a repeat of earlier lines of the part of the
            // newest start (a feed repeats the lines of its own job): from any of them, as
            // long as it comes, also one that stops before the newest line. Repeats from
            // any line of a log read as a whole are tried in `run_view_replay`. Lines of a
            // part that was thrown away, repeated after a resume with the same losses,
            // cannot be told from new lines by their content: events carry no line number.
            let part = log[..index]
                .iter()
                .rposition(|event| matches!(event, Event::Started { .. }))
                .unwrap_or(0);
            // Not while the view holds lines back itself: a repeat of lines it holds that
            // stops early is not told apart either (see `RunView::apply`). After the end of
            // a part, a feed repeats up to that end.
            if index > part && !view.holds_back() && dice.below(3) == 0 {
                let ended = log[index - 1].is_final();
                let from = part + dice.below((index - part) as u64) as usize;
                let to = if ended {
                    index
                } else {
                    from + 1 + dice.below((index - from) as u64) as usize
                };
                for earlier in &log[from..to] {
                    view.apply(earlier);
                    fed.push(format!("again {earlier:?}"));
                }
            }
            view.apply(line);
            fed.push(format!("new {line:?}"));
            if !view.holds_back() {
                assert_eq!(
                    shown(&view),
                    of_log(&log[..=index]),
                    "after line {index} of {log:#?}\nfed: {fed:#?}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 10_000, "only {checked} states were compared");
}

#[test]
fn a_repeated_start_followed_by_new_steps_keeps_the_curve_and_the_checkpoints() {
    let mut view = RunView::default();
    for event in [started(0), step(1, 2.0), checkpoint(1), step(2, 1.5)] {
        view.apply(&event);
    }
    assert!(!view.apply(&started(0)));
    assert!(view.apply(&step(3, 1.0)));
    assert_eq!(
        shown(&view).0,
        [
            (1, 2.0_f64.to_bits()),
            (2, 1.5_f64.to_bits()),
            (3, 1.0_f64.to_bits())
        ]
    );
    assert_eq!(view.last_checkpoint().map(|saved| saved.step), Some(1));
    assert_eq!(view.last_step(), 3);
}

#[test]
fn a_run_that_starts_again_after_it_was_cancelled_is_going_at_once() {
    let mut view = RunView::default();
    for event in [
        started(0),
        step(1, 1.0),
        step(2, 0.5),
        Event::Cancelled { step: 2 },
    ] {
        view.apply(&event);
    }
    assert_eq!(view.status(), RunStatus::Cancelled);
    // The same steps again: deterministic training from the same start.
    for event in [started(0), step(1, 1.0), step(2, 0.5)] {
        view.apply(&event);
        assert_eq!(view.status(), RunStatus::Incomplete, "after {event:?}");
    }
    view.apply(&step(3, 0.25));
    assert_eq!(view.status(), RunStatus::Incomplete);
    assert_eq!(view.last_step(), 3);
    assert_eq!(view.points().len(), 3);
}
