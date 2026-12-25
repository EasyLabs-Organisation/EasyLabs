//! Every public function of the workbench that takes a number or a duration, at 0, 1 and
//! the largest value: none panics, and each keeps its promise there. (The limits of the
//! task runner are tried in `tasks`.)

use easylabs_ir::{Event, Language};
use easylabs_workbench::{
    ActionId, Clock, Diagnosis, DiagnosisScheduler, FakeCore, GraphCheck, ManualClock,
    PaletteTarget, RecentActions, RunView, SnapshotHistory, TaskContext, decimate, format_float,
};
use std::time::Duration;

const COUNTS: [u64; 4] = [0, 1, 2, u64::MAX];
const SIZES: [usize; 4] = [0, 1, 2, usize::MAX];

#[test]
fn the_manual_clock_saturates_instead_of_wrapping() {
    for start in COUNTS {
        for step in COUNTS {
            let clock = ManualClock::new(start);
            clock.advance(step);
            assert_eq!(clock.now_ms(), start.saturating_add(step));
            clock.set(step);
            assert_eq!(clock.now_ms(), step);
        }
    }
}

#[test]
fn a_curve_is_thinned_for_every_number_of_buckets_and_every_range() {
    let points: Vec<(u64, f64)> = (0..1_000)
        .map(|x| (x, (x as f64).sin()))
        .chain([(1_000, f64::NAN), (u64::MAX, 1.0)])
        .collect();
    let ranges = [
        0.0..=0.0,
        0.0..=1.0,
        0.0..=f64::MAX,
        f64::MIN..=f64::MAX,
        f64::NEG_INFINITY..=f64::INFINITY,
        f64::NAN..=1.0,
        2.0..=1.0,
    ];
    for buckets in SIZES {
        for range in ranges.clone() {
            let kept = decimate(&points, range.clone(), buckets);
            if buckets == 0 {
                assert!(kept.is_empty());
            }
            assert!(kept.len() <= points.len(), "{buckets} {range:?}");
            // Only the step that has no number breaks the line, between two that have one.
            for (index, [x, y]) in kept.iter().enumerate() {
                let breaks = *x == 1_000.0 && index > 0 && index + 1 < kept.len();
                assert!(y.is_finite() || breaks, "{buckets} {range:?}: {x} {y}");
            }
        }
    }
    assert!(decimate(&[], 0.0..=1.0, usize::MAX).is_empty());
}

#[test]
fn the_scheduler_of_checks_waits_for_every_quiet_time_and_moment() {
    for quiet in COUNTS {
        for edit in COUNTS {
            for now in COUNTS {
                let mut scheduler = DiagnosisScheduler::new(quiet);
                assert_eq!(scheduler.wait_ms(now), None);
                scheduler.on_edit(u64::MAX, edit);
                let left = scheduler.wait_ms(now).unwrap();
                assert!(left <= quiet);
                match scheduler.due(now) {
                    Some(revision) => {
                        assert_eq!(left, 0);
                        assert_eq!(revision, u64::MAX);
                        scheduler.accept(revision);
                    }
                    None => assert!(left > 0),
                }
                scheduler.accept(0);
                scheduler.accept(1);
            }
        }
    }
}

#[test]
fn a_history_keeps_at_most_its_limit_of_steps() {
    for limit in SIZES {
        let mut history = SnapshotHistory::new(limit);
        for value in 0..5_u64 {
            history.commit(value, value + 1, None);
        }
        for merge in [Some(0), Some(1), Some(u64::MAX), Some(u64::MAX)] {
            history.commit(10, 11, merge);
        }
        assert!(history.len() <= limit, "{limit}");
        while history.undo().is_some() {}
        assert!(!history.can_undo());
    }
}

#[test]
fn a_number_is_written_with_every_count_of_decimals() {
    for value in [
        0.0,
        1.0,
        -1.0,
        f64::MAX,
        f64::MIN_POSITIVE,
        f64::NAN,
        f64::INFINITY,
    ] {
        for decimals in [0, 1, u8::MAX] {
            for language in [Language::En, Language::De] {
                let text = format_float(value, decimals, language);
                assert!(!text.is_empty());
                if language == Language::De {
                    assert!(!text.contains('.'), "{text}");
                }
            }
        }
    }
}

#[test]
fn the_recent_actions_keep_at_most_their_limit() {
    for limit in SIZES {
        let mut recent = RecentActions::new(limit);
        for id in ActionId::all().into_iter().take(5) {
            recent.record(PaletteTarget::Action(id));
        }
        assert_eq!(recent.len(), limit.min(5), "{limit}");
        assert_eq!(recent.limit(), limit);
    }
}

#[test]
fn the_progress_of_a_run_is_a_share_for_every_total() {
    let clock = ManualClock::new(0);
    for total in COUNTS {
        for done in COUNTS {
            let mut view = RunView::default().with_total_steps(total);
            view.apply(&Event::Step {
                step: done,
                loss: 1.0,
                learning_rate: 0.1,
            });
            let share = view.progress(total);
            assert!((0.0..=1.0).contains(&share), "{done}/{total}: {share}");
            let _ = view.eta_ms(&clock);
            let _ = view.trend();
        }
    }
}

#[test]
fn a_task_reports_progress_with_every_count() {
    let task = TaskContext::detached();
    for done in COUNTS {
        for total in [None, Some(0), Some(1), Some(u64::MAX)] {
            task.report(done, total, None);
        }
    }
}

#[test]
fn problems_of_every_revision_are_ordered() {
    let check = GraphCheck {
        parameter_count: Some(u64::MAX),
        ..GraphCheck::default()
    };
    for revision in COUNTS {
        let stamp = easylabs_graph_model::DocStamp {
            revision,
            ..easylabs_graph_model::DocStamp::default()
        };
        let (_, problems) = Diagnosis::from_check(&check, stamp);
        assert!(problems.is_empty());
    }
}

#[test]
fn the_stand_in_core_takes_every_delay() {
    for delay in [Duration::ZERO, Duration::from_nanos(1), Duration::MAX] {
        let _ = FakeCore::builder().delay(delay).build();
    }
}
