//! Events the view has seen already change nothing, wherever a repeat begins: a feed that
//! repeats lines from any point of the log, its start included, leaves the curve, the
//! checkpoints and the state as they were. A start that is really new (a resume from a
//! checkpoint, also one from the same step as the start before) still replaces what came
//! after it, as soon as an event shows that it is new.

mod forms_support;

use easylabs_ir::{Event, RunStatus};
use easylabs_workbench::RunView;
use forms_support::{checkpoint, started, step};

/// The curve (losses bit for bit), the last checkpoint, the state, the last step and the
/// step to resume from.
type Shown = (Vec<(u64, u64)>, Option<u64>, RunStatus, u64, Option<u64>);

/// What the window shows of a view.
fn shown(view: &RunView) -> Shown {
    (
        view.points()
            .iter()
            .map(|(done, loss)| (*done, loss.to_bits()))
            .collect(),
        view.last_checkpoint().map(|saved| saved.step),
        view.status(),
        view.last_step(),
        view.resume_step(),
    )
}

fn view_of(events: &[Event]) -> RunView {
    let mut view = RunView::default();
    for event in events {
        view.apply(event);
    }
    view
}

/// Logs as a run writes them: a plain run, one that was cancelled and resumed, one whose
/// worker stopped without a word and was resumed from the same checkpoint twice.
fn logs() -> Vec<Vec<Event>> {
    vec![
        vec![
            started(0),
            step(1, 2.0),
            checkpoint(1),
            step(2, f64::NAN),
            step(3, 1.5),
        ],
        vec![
            started(0),
            step(1, 2.0),
            step(2, 1.8),
            checkpoint(2),
            step(3, 1.7),
            Event::Cancelled { step: 3 },
            started(2),
            step(3, 1.6),
            step(4, 1.4),
        ],
        vec![
            started(0),
            step(1, 2.0),
            checkpoint(1),
            step(2, 1.9),
            started(1),
            step(2, 1.85),
            step(3, 1.7),
            started(1),
            step(2, 1.83),
        ],
    ]
}

#[test]
fn a_repeat_from_any_point_of_the_log_changes_nothing() {
    for log in logs() {
        let whole = view_of(&log);
        for from in 0..log.len() {
            let mut view = whole.clone();
            for (at, event) in log[from..].iter().enumerate() {
                let changed = view.apply(event);
                assert!(
                    !changed,
                    "repeat from line {from}, line {}: {event:?}",
                    from + at
                );
                assert_eq!(
                    shown(&view),
                    shown(&whole),
                    "repeat from line {from}, after line {} of {log:?}",
                    from + at
                );
            }
            // The run goes on after the repeat: a new step is taken.
            let next = view.last_step() + 1;
            let before = view.points().len();
            if view.status() == RunStatus::Incomplete {
                assert!(view.apply(&step(next, 0.5)), "repeat from line {from}");
                assert_eq!(view.points().len(), before + 1);
            }
        }
    }
}

#[test]
fn a_start_from_the_same_step_that_brings_other_steps_replaces_them() {
    let mut view = view_of(&[started(40), step(41, 1.0), step(42, 0.9), step(43, 0.8)]);
    // The worker stopped without a word and was resumed from the same checkpoint.
    view.apply(&started(40));
    view.apply(&step(41, 1.1));
    assert_eq!(
        shown(&view).0,
        [(41, 1.1_f64.to_bits())],
        "the steps after the start are the new ones"
    );
    assert_eq!(view.last_step(), 41);
}

#[test]
fn a_repeated_start_keeps_the_checkpoints_above_it() {
    let mut view = view_of(&[started(0), step(1, 2.0), checkpoint(1), step(2, 1.5)]);
    view.apply(&started(0));
    assert_eq!(view.points().len(), 2);
    assert_eq!(view.last_checkpoint().map(|saved| saved.step), Some(1));
    assert_eq!(view.last_step(), 2);
}
