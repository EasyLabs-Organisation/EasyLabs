//! What is decided about processes that a cap can only look at: macOS holds no program to a
//! bound by itself, so EasyLabs looks at them many times a second and acts.
//!
//! This part decides and touches no process, so it is the same, and tested, on every system.
//! Asking the system and acting is the part of the system (`macos.rs`).

use crate::{CapLimits, Ended};
use std::{collections::BTreeMap, time::Duration};

const BYTES_PER_MIB: u64 = 1024 * 1024;

/// The time between two looks: twenty in a second.
pub(crate) const LOOK: Duration = Duration::from_millis(50);

/// After this many looks in a row without an answer of the system the processes are ended:
/// then nothing bounds them any more. It is one second.
const BLIND_LOOKS: u32 = 20;

/// The processor time that is saved up at most for later, as time in which the processes do
/// nothing: two looks. A pause does not let them take the whole machine afterwards.
const SAVED: Duration = Duration::from_millis(100);

/// What the processes under a cap use, as one look finds it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    /// The memory they hold together, in bytes.
    pub(crate) memory_bytes: u64,
    /// The processor time of each since it began, by its number.
    pub(crate) processor: BTreeMap<i32, Duration>,
}

/// What is to be done with the processes after a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// They stay as they are.
    Nothing,
    /// They are stopped until [`Step::GoOn`]: they used more than their share.
    Hold,
    /// They go on.
    GoOn,
    /// They are ended.
    End(Ended),
}

/// The state between the looks at the processes under one cap.
#[derive(Debug)]
pub(crate) struct Watch {
    allowed_mib: u32,
    cores: u32,
    before: BTreeMap<i32, Duration>,
    /// The processor time they may still use, in nanoseconds; below zero what they used too much.
    credit: i128,
    held: bool,
    blind: u32,
}

/// The share of `cores` that `percent` percent are: rounded down to whole ones, at least one.
/// It is the share a child gets on Linux as well.
pub(crate) fn share_of_cores(cores: usize, percent: u8) -> u32 {
    let cores = u32::try_from(cores).unwrap_or(u32::MAX);
    (cores.saturating_mul(u32::from(percent)) / 100).max(1)
}

impl Watch {
    /// The watch over processes that may use `cores` cores and the memory of `limits`.
    pub(crate) fn new(limits: CapLimits, cores: u32) -> Self {
        Self {
            allowed_mib: limits.memory_mib,
            cores,
            before: BTreeMap::new(),
            credit: 0,
            held: false,
            blind: 0,
        }
    }

    /// What to do after a look that found `usage`, or no answer of the system, `passed` after
    /// the look before.
    pub(crate) fn look(&mut self, passed: Duration, usage: Option<Usage>) -> Step {
        let Some(usage) = usage else {
            self.blind += 1;
            return if self.blind >= BLIND_LOOKS {
                Step::End(Ended::Unmeasured)
            } else {
                Step::Nothing
            };
        };
        self.blind = 0;
        let held_mib = usage.memory_bytes.div_ceil(BYTES_PER_MIB);
        if held_mib > u64::from(self.allowed_mib) {
            return Step::End(Ended::OverMemory {
                held_mib,
                allowed_mib: self.allowed_mib,
            });
        }
        let share = |time: Duration| nanos(time) * i128::from(self.cores);
        let used: i128 = usage
            .processor
            .iter()
            .map(|(process, time)| {
                // A process that was not there before began since then.
                let before = self.before.get(process).copied().unwrap_or_default();
                nanos(time.saturating_sub(before))
            })
            .sum();
        self.credit = (self.credit + share(passed) - used).min(share(SAVED));
        self.before = usage.processor;
        if !self.held && self.credit < 0 {
            self.held = true;
            Step::Hold
        } else if self.held && self.credit >= 0 {
            self.held = false;
            Step::GoOn
        } else {
            Step::Nothing
        }
    }
}

/// `time` in nanoseconds, with room for sums and differences.
fn nanos(time: Duration) -> i128 {
    i128::try_from(time.as_nanos()).unwrap_or(i128::MAX / 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::{BLIND_LOOKS, BYTES_PER_MIB, LOOK, Step, Usage, Watch, share_of_cores};
    use crate::{CapLimits, Ended};
    use std::time::Duration;

    fn watch(memory_mib: u32, cores: u32) -> Watch {
        let limits = CapLimits {
            cpu_percent: 50,
            memory_mib,
        };
        Watch::new(limits, cores)
    }

    fn mib(count: u64) -> u64 {
        count * BYTES_PER_MIB
    }

    /// Lets one process that wants `wanted` cores all the time run for `looks` looks under a
    /// share of `cores`; the processor time it got and how often it was held.
    fn run(wanted: u32, cores: u32, looks: u32) -> (Duration, u32) {
        let mut watch = watch(1024, cores);
        let mut used = Duration::ZERO;
        let mut held = false;
        let mut holds = 0;
        for _ in 0..looks {
            if !held {
                used += LOOK * wanted;
            }
            let usage = Usage {
                memory_bytes: mib(1),
                processor: [(7, used)].into(),
            };
            match watch.look(LOOK, Some(usage)) {
                Step::Nothing => {}
                Step::Hold => {
                    assert!(!held);
                    held = true;
                    holds += 1;
                }
                Step::GoOn => {
                    assert!(held);
                    held = false;
                }
                Step::End(reason) => panic!("it was ended: {reason:?}"),
            }
        }
        (used, holds)
    }

    #[test]
    fn a_share_of_the_cores_is_rounded_down_but_never_empty() {
        for (cores, percent, share) in [
            (8, 100, 8),
            (8, 50, 4),
            (8, 74, 5),
            (10, 25, 2),
            (8, 1, 1),
            (1, 50, 1),
        ] {
            assert_eq!(share_of_cores(cores, percent), share, "{cores} {percent}");
        }
    }

    #[test]
    fn who_keeps_to_the_share_is_never_held() {
        for wanted in [0, 1, 4] {
            let (used, holds) = run(wanted, 4, 200);
            assert_eq!((used, holds), (LOOK * wanted * 200, 0));
        }
    }

    #[test]
    fn who_wants_more_gets_the_share_on_average() {
        // Ten seconds, in which the share comes to ten seconds for each core.
        for (wanted, cores) in [(8, 4), (8, 1), (3, 2)] {
            let (used, holds) = run(wanted, cores, 200);
            let share = Duration::from_secs(10) * cores;
            assert!(holds > 0);
            assert!(used <= share + LOOK * wanted, "{wanted} {cores}: {used:?}");
            assert!(used >= share.mul_f64(0.9), "{wanted} {cores}: {used:?}");
        }
    }

    #[test]
    fn a_pause_is_not_saved_up_for_later() {
        let mut watch = watch(1024, 1);
        let of = |used: Duration| Usage {
            memory_bytes: mib(1),
            processor: [(7, used)].into(),
        };
        let minute = Duration::from_secs(60);
        assert_eq!(watch.look(minute, Some(of(LOOK))), Step::Nothing);
        // Eight cores at once after a minute of nothing.
        let burst = watch.look(LOOK, Some(of(LOOK * 9)));
        assert_eq!(burst, Step::Hold);
    }

    #[test]
    fn processes_count_together_and_from_their_beginning() {
        let mut watch = watch(100, 1);
        let two = |first: Duration, second: Duration| Usage {
            memory_bytes: mib(80),
            processor: [(7, first), (8, second)].into(),
        };
        assert_eq!(watch.look(LOOK, Some(two(LOOK, LOOK))), Step::Hold);
        // One of the two is gone, which gives nothing back.
        let one = Usage {
            memory_bytes: mib(40),
            processor: [(8, LOOK)].into(),
        };
        assert_eq!(watch.look(LOOK, Some(one)), Step::GoOn);
    }

    #[test]
    fn more_memory_than_allowed_ends_them_with_both_numbers() {
        let usage = |memory_bytes| {
            Some(Usage {
                memory_bytes,
                ..Usage::default()
            })
        };
        let mut watch = watch(100, 1);
        assert_eq!(watch.look(LOOK, usage(mib(100))), Step::Nothing);
        assert_eq!(
            watch.look(LOOK, usage(mib(100) + 1)),
            Step::End(Ended::OverMemory {
                held_mib: 101,
                allowed_mib: 100
            })
        );
    }

    /// The bound must not go because the system stops to answer; one missing answer is none.
    #[test]
    fn processes_nobody_can_measure_are_ended_after_a_second() {
        let mut watch = watch(100, 1);
        for _ in 1..BLIND_LOOKS {
            assert_eq!(watch.look(LOOK, None), Step::Nothing);
        }
        assert_eq!(watch.look(LOOK, Some(Usage::default())), Step::Nothing);
        for _ in 1..BLIND_LOOKS {
            assert_eq!(watch.look(LOOK, None), Step::Nothing);
        }
        assert_eq!(watch.look(LOOK, None), Step::End(Ended::Unmeasured));
        assert_eq!(LOOK * BLIND_LOOKS, Duration::from_secs(1));
    }
}
