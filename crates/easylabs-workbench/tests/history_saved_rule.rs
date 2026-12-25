//! "Not modified" is only ever said of the value that was saved, whatever way the history
//! went: new changes, merged changes (also one that merges back to where it began), undo,
//! redo, saving again, clearing. And no more steps are kept than the limit allows.

use easylabs_workbench::SnapshotHistory;

/// A small generator of numbers, the same in every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
}

#[test]
fn not_modified_is_only_said_of_the_saved_value() {
    for limit in [0_usize, 1, 3, 8] {
        for seed in [1_u64, 7, 42, 2026, 20_261_220] {
            let mut numbers = Numbers(seed);
            let mut history = SnapshotHistory::new(limit);
            let mut value = 8_u64;
            let mut saved = Some(value);
            for round in 0..4_000 {
                match numbers.next(8) {
                    0..=3 => {
                        let next = [8, 16, 32, 48][numbers.next(4) as usize];
                        let merge = match numbers.next(3) {
                            0 => None,
                            key => Some(key),
                        };
                        history.commit(value, next, merge);
                        value = next;
                    }
                    4 => {
                        if let Some(back) = history.undo() {
                            value = back;
                        }
                    }
                    5 => {
                        if let Some(again) = history.redo() {
                            value = again;
                        }
                    }
                    6 => {
                        history.mark_saved();
                        saved = Some(value);
                        assert!(!history.is_modified());
                    }
                    _ => {
                        if numbers.next(20) == 0 {
                            history.clear();
                            // What is saved is not known any more.
                            saved = None;
                        }
                    }
                }
                if !history.is_modified() {
                    assert_eq!(
                        Some(value),
                        saved,
                        "limit {limit}, seed {seed}, round {round}: 'not modified' said of \
                         another value"
                    );
                }
                assert!(history.len() <= limit, "limit {limit}, round {round}");
            }
        }
    }
}
