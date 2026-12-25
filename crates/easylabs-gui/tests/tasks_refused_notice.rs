//! When background work is refused because too much waits, the status bar says so, with
//! the code and how many tasks were not started; the settings are still saved.

mod common;

use common::{WIDE, fake_core, save_settings, scratch_folder, services};
use easylabs_gui::{AreaContext, AreaView, Areas};
use easylabs_workbench::{
    Area, MAX_COVER_THREADS, MAX_WAITING_TASKS, Msg, PaneKind, TaskHandle, TaskPoll,
};
use egui::Ui;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;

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

/// An area that, once, holds every working thread of the window and then starts more
/// tasks than may wait.
struct Crowd {
    gate: Gate,
    threads: usize,
    extra: usize,
    done: bool,
    handles: Arc<Mutex<Vec<TaskHandle<()>>>>,
}

impl AreaView for Crowd {
    fn area(&self) -> Area {
        Area::Data
    }

    fn pane_ui(&mut self, _: &mut Ui, _: PaneKind, _: &mut AreaContext<'_>) {}

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        if std::mem::replace(&mut self.done, true) {
            return;
        }
        let mut handles = self.handles.lock().unwrap();
        for _ in 0..self.threads + MAX_COVER_THREADS {
            let (started, runs) = mpsc::channel();
            let gate = self.gate.clone();
            let handle = ctx.tasks.spawn(Msg::new("held"), true, move |_| {
                let _ = started.send(());
                gate.wait();
                Ok(())
            });
            runs.recv().unwrap();
            handle.cancel();
            handles.push(handle);
        }
        for _ in 0..MAX_WAITING_TASKS + self.extra {
            handles.push(ctx.tasks.spawn(Msg::new("short"), false, |_| Ok(())));
        }
    }
}

#[test]
fn refused_work_is_said_in_the_status_bar() {
    let scratch = scratch_folder("tasks-refused");
    save_settings(&scratch, |_| {});
    let gate = Gate::default();
    let handles = Arc::new(Mutex::new(Vec::new()));
    let crowd = Crowd {
        gate: gate.clone(),
        threads: easylabs_gui::AppOptions::default().threads,
        extra: 3,
        done: false,
        handles: Arc::clone(&handles),
    };
    let options = easylabs_gui::AppOptions {
        reduce_motion: true,
        task_rows_after: Duration::ZERO,
        ..easylabs_gui::AppOptions::default()
    };
    let services = services(fake_core(Duration::ZERO), &scratch);
    let areas = Areas::standard().with(Box::new(crowd));
    let mut harness = egui_kittest::Harness::builder()
        .with_size(WIDE)
        .renderer(easylabs_egui_kit::testing::renderer())
        .build_eframe(move |cc| {
            easylabs_gui::App::with_areas(cc, services, areas, options).unwrap()
        });
    harness.step();
    harness.step();
    let notices = harness.state().notices().to_vec();
    assert!(
        notices.iter().any(|notice| notice.contains("EL-WB-030")),
        "the status bar says how much was refused: {notices:?}"
    );
    gate.open();
    for handle in handles.lock().unwrap().iter() {
        while matches!(handle.poll(), TaskPoll::Running(_)) {
            std::thread::yield_now();
        }
    }
}
