//! When a background read of the area Start that did not work is tried again.
//!
//! The rule: a read that failed is never started again in the frame after; it waits a
//! back-off that doubles with every failure in a row, from [`FIRST_WAIT_MS`] up to
//! [`LONGEST_WAIT_MS`]. A read the task runner refused because too many tasks waited may go
//! earlier, as soon as the runner has room again. While it waits, the window is asked for
//! one frame at the moment the back-off ends, never for one in every frame.

/// The back-off after the first failure, in milliseconds.
pub const FIRST_WAIT_MS: u64 = 250;

/// The longest back-off, in milliseconds.
pub const LONGEST_WAIT_MS: u64 = 8_000;

/// Why the last try did not work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The task runner refused it: too many tasks waited. It may go once there is room.
    Refused,
    /// It started and failed, or was cancelled: only the back-off ends the wait.
    Failed,
}

/// The tries of one read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Retry {
    /// Failures in a row.
    failures: u32,
    /// The last failure, and the moment (on the clock of the window) its back-off ends.
    waiting: Option<(Failure, u64)>,
}

impl Retry {
    /// The back-off after `failures` failures in a row.
    fn wait_after(failures: u32) -> u64 {
        let doublings = failures.saturating_sub(1).min(16);
        FIRST_WAIT_MS
            .saturating_mul(1_u64 << doublings)
            .min(LONGEST_WAIT_MS)
    }

    /// The try started at `now` did not work, for `why`.
    pub fn failed(&mut self, why: Failure, now: u64) {
        self.failures = self.failures.saturating_add(1);
        let wait = Self::wait_after(self.failures);
        self.waiting = Some((why, now.saturating_add(wait)));
    }

    /// The try worked: the next failure waits the shortest back-off again.
    pub fn worked(&mut self) {
        *self = Self::default();
    }

    /// Whether a try may start at `now`; `room` says whether the task runner has room.
    pub fn may_try(&self, now: u64, room: bool) -> bool {
        match self.waiting {
            None => true,
            Some((why, until)) => now >= until || (why == Failure::Refused && room),
        }
    }

    /// How long until the back-off ends, if a try waits for it: the window asks for a frame
    /// then.
    pub fn wait_ms(&self, now: u64) -> Option<u64> {
        self.waiting.map(|(_, until)| until.saturating_sub(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_back_off_doubles_and_stops_at_the_longest_wait() {
        let mut retry = Retry::default();
        let mut now = 0;
        let mut waits = Vec::new();
        for _ in 0..40 {
            retry.failed(Failure::Failed, now);
            let wait = retry.wait_ms(now).expect("a try waits");
            waits.push(wait);
            now += wait;
        }
        assert_eq!(&waits[..7], &[250, 500, 1_000, 2_000, 4_000, 8_000, 8_000]);
        assert!(
            waits
                .iter()
                .all(|wait| (FIRST_WAIT_MS..=LONGEST_WAIT_MS).contains(wait))
        );
        assert!(waits.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    /// Every failure, every moment around the end of the back-off and both states of the
    /// runner: a try starts before the end only after a refusal and only with room, and
    /// never in the same moment as the failure without room.
    #[test]
    fn a_try_waits_for_the_back_off_or_for_room_after_a_refusal() {
        for failures in 1..=8_u32 {
            for why in [Failure::Refused, Failure::Failed] {
                let mut retry = Retry::default();
                for _ in 0..failures {
                    retry.failed(why, 1_000);
                }
                let until = 1_000 + Retry::wait_after(failures);
                for now in [1_000, 1_001, until - 1, until, until + 1, u64::MAX] {
                    for room in [false, true] {
                        let expected = now >= until || (why == Failure::Refused && room);
                        assert_eq!(
                            retry.may_try(now, room),
                            expected,
                            "{failures} failures, {why:?}, at {now}, room {room}"
                        );
                    }
                }
                assert!(
                    !retry.may_try(1_000, false),
                    "no try in the moment of the failure"
                );
                retry.worked();
                assert!(retry.may_try(1_000, false));
                assert_eq!(retry.wait_ms(1_000), None);
                assert_eq!(retry, Retry::default());
            }
        }
    }

    /// However often a read fails, the tries over a stretch of time stay few: over one
    /// minute of frames every millisecond without room, at most one try per back-off.
    #[test]
    fn tries_without_room_stay_few_however_many_frames_come() {
        let mut retry = Retry::default();
        let mut tries = 0;
        for now in 0..60_000_u64 {
            if retry.may_try(now, false) {
                tries += 1;
                retry.failed(Failure::Refused, now);
            }
        }
        // 0, 250, 750, 1 750, 3 750, 7 750, then every 8 s up to 55 750: 12 tries.
        assert_eq!(tries, 12);
    }
}
