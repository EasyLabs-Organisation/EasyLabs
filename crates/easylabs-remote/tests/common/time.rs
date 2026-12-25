//! Wall-clock helpers for the fake server, and a helper that moves the test clock.

use easylabs_remote::ManualClock;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Moves a test clock on by a step each time whoever waits on it has read it twice more,
/// until it is stopped. So a time limit on that clock runs out however its start falls
/// between two readings, and never because the computer is slow.
pub struct ClockMover {
    stop: Arc<AtomicBool>,
    moves: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl ClockMover {
    pub fn start(clock: &Arc<ManualClock>, step: Duration) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let moves = Arc::new(AtomicU32::new(0));
        let (stopped, moved, clock) = (Arc::clone(&stop), Arc::clone(&moves), Arc::clone(clock));
        let thread = thread::spawn(move || {
            let patience = Instant::now();
            while !stopped.load(Ordering::SeqCst) {
                let seen = clock.reads();
                while clock.reads() < seen + 2 && !stopped.load(Ordering::SeqCst) {
                    assert!(
                        patience.elapsed() < Duration::from_secs(120),
                        "nobody waits on the clock"
                    );
                    thread::sleep(Duration::from_millis(1));
                }
                if !stopped.load(Ordering::SeqCst) {
                    clock.advance(step);
                    moved.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
        Self {
            stop,
            moves,
            thread: Some(thread),
        }
    }

    /// Stops the helper and returns how often it moved the clock.
    pub fn stop(mut self) -> u32 {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().expect("clock mover");
        }
        self.moves.load(Ordering::SeqCst)
    }
}

impl Drop for ClockMover {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// `seconds` since 1970 as RFC 3339 in UTC with fractional seconds, like Google writes it.
pub fn rfc3339(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.123456Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}
