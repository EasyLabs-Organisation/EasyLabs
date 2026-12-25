//! When reading the lessons is refused because too many tasks wait, the area Start does not
//! try again in every frame: it waits a back-off on the clock of the window, or until the
//! task runner has room again, and asks for a frame when the back-off ends.

mod common;

use common::{PATIENCE, WIDE, fake_core, save_settings, scratch_folder, services};
use easylabs_gui::{AppOptions, AreaContext, AreaView, Areas, StartArea};
use easylabs_workbench::{
    Area, Clock, MAX_COVER_THREADS, MAX_WAITING_TASKS, ManualClock, Msg, PaneKind, TaskHandle,
    TaskPoll,
};
use egui::{Ui, ViewportId};
use egui_kittest::kittest::Queryable as _;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    fn wait(&self) {
        let (open, changed) = &*self.0;
        let mut open = open.lock().unwrap();
        while !*open {
            open = changed.wait(open).unwrap();
        }
    }

    fn open(&self) {
        let (open, changed) = &*self.0;
        *open.lock().unwrap() = true;
        changed.notify_all();
    }
}

#[derive(Default)]
struct Log {
    /// The tasks the runner had refused, as seen at the start of every frame.
    refused: Vec<u64>,
    held: Vec<TaskHandle<()>>,
    waiting: Vec<TaskHandle<()>>,
}

/// An area that, in its first update, holds every working thread and fills the line of
/// waiting tasks, and then notes in every frame how many tasks the runner refused.
struct Crowd {
    gate: Gate,
    filled: bool,
    log: Arc<Mutex<Log>>,
}

impl AreaView for Crowd {
    fn area(&self) -> Area {
        Area::Data
    }

    fn pane_ui(&mut self, _: &mut Ui, _: PaneKind, _: &mut AreaContext<'_>) {}

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        let mut log = self.log.lock().unwrap();
        log.refused.push(ctx.tasks.refused());
        if std::mem::replace(&mut self.filled, true) {
            return;
        }
        let threads = AppOptions::default().threads;
        for _ in 0..threads + MAX_COVER_THREADS {
            let (started, runs) = mpsc::channel();
            let gate = self.gate.clone();
            let handle = ctx.tasks.spawn(Msg::new("held"), true, move |_| {
                let _ = started.send(());
                gate.wait();
                Ok(())
            });
            runs.recv().unwrap();
            handle.cancel();
            log.held.push(handle);
        }
        for _ in 0..MAX_WAITING_TASKS {
            log.waiting
                .push(ctx.tasks.spawn(Msg::new("short"), true, |_| Ok(())));
        }
        assert!(!ctx.tasks.has_room(), "the line is full");
    }
}

fn refused_now(log: &Mutex<Log>) -> u64 {
    *log.lock().unwrap().refused.last().unwrap()
}

#[test]
fn a_refused_read_of_the_lessons_waits_for_a_back_off_or_for_room() {
    let scratch = scratch_folder("lessons-retry");
    save_settings(&scratch, |_| {});
    let gate = Gate::default();
    let log = Arc::new(Mutex::new(Log::default()));
    let crowd = Crowd {
        gate: gate.clone(),
        filled: false,
        log: Arc::clone(&log),
    };
    let clock = Arc::new(ManualClock::new(0));
    let services = services(fake_core(Duration::ZERO), &scratch)
        .with_clock(Arc::clone(&clock) as Arc<dyn Clock>);
    // Start comes last, so that the line is full when it first tries to read.
    let areas = Areas::standard()
        .with(Box::new(crowd))
        .with(Box::new(StartArea::new()));
    let options = AppOptions {
        reduce_motion: true,
        task_rows_after: Duration::ZERO,
        ..AppOptions::default()
    };
    let mut harness = egui_kittest::Harness::builder()
        .with_size(WIDE)
        .renderer(easylabs_egui_kit::testing::renderer())
        .build_eframe(move |cc| {
            easylabs_gui::App::with_areas(cc, services, areas, options).unwrap()
        });

    harness.step();
    harness.step();
    let after_first = refused_now(&log);
    assert!(after_first >= 1, "the first read was refused");

    // Many frames, for whatever reason they come, while the clock stands: no new try.
    for _ in 0..40 {
        harness.step();
        let delay = harness
            .output()
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay)
            .unwrap_or(Duration::MAX);
        assert!(
            delay <= Duration::from_millis(250),
            "the window is asked for a frame when the back-off ends, not later: {delay:?}"
        );
    }
    harness.step();
    assert_eq!(
        refused_now(&log),
        after_first,
        "the area tried again in the frames before the back-off ended"
    );

    // The back-off ends: one try, refused again, and the next back-off is longer.
    clock.advance(250);
    harness.step();
    harness.step();
    assert_eq!(
        refused_now(&log),
        after_first + 1,
        "one try when the back-off ends"
    );
    clock.advance(400);
    for _ in 0..20 {
        harness.step();
    }
    assert_eq!(
        refused_now(&log),
        after_first + 1,
        "the second back-off is longer than the first"
    );

    // Room comes back before the back-off ends: the read goes at once.
    {
        let log = log.lock().unwrap();
        for task in &log.waiting {
            task.cancel();
        }
    }
    gate.open();
    let started = Instant::now();
    loop {
        harness.step();
        if harness
            .query_all_by_label("Lessons · 0 of 6 done")
            .next()
            .is_some()
        {
            break;
        }
        assert!(
            started.elapsed() < PATIENCE,
            "the lessons were not read once the runner had room"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        clock.now_ms(),
        650,
        "the clock did not move: room alone let the read go"
    );
    let log = log.lock().unwrap();
    for handle in log.held.iter().chain(log.waiting.iter()) {
        while matches!(handle.poll(), TaskPoll::Running(_)) {
            std::thread::yield_now();
        }
    }
}
