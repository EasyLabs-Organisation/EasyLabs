//! Work in the background: a slow core never holds up a frame, its progress shows in the
//! status bar and it can be cancelled there. The window opens no connection by itself. The
//! command line of the last action can be copied. Without a file dialog of the system, a
//! path is asked for in the window.

mod common;

use common::{
    PATIENCE, WIDE, create_project, fake_core, gated::GatedCore, harness, harness_with_options,
    press, project_folder, save_settings, scratch_folder, services, services_of, settle,
};
use easylabs_api::{CommandLevel, CommandSpec};
use easylabs_components::{Download, Entry, FileSpec, Source, SourceError};
use easylabs_gui::{
    App, AppOptions, AreaContext, AreaView, Areas, NoFonts, PromptFileDialogs, PromptQueue,
    Services,
};
use easylabs_workbench::{Area, Arrangement, Core, Dialog, FakeCore, PaneKind};
use egui::accesskit::Role;
use egui::{Key, Modifiers, OutputCommand, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// The longest a frame may take in [`frames_stay_short_while_a_slow_core_works`].
const FRAME_BUDGET: Duration = Duration::from_millis(16);

/// Most tasks end at once. A row for each of them would come and go, and everything above the
/// status bar would jump with it.
#[test]
fn a_task_gets_its_row_only_once_it_runs_for_a_moment() {
    let scratch = scratch_folder("late-row");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let (core, gate) = GatedCore::new(core);
    // The keys alone take several frames, and each lasts a quarter of a second here.
    let options = AppOptions {
        reduce_motion: true,
        task_rows_after: Duration::from_secs(3),
        ..AppOptions::default()
    };
    assert!(AppOptions::default().task_rows_after > Duration::ZERO);
    let services = services_of(core, &scratch);
    let mut harness = harness_with_options(services, Areas::standard(), WIDE, options);
    settle(&mut harness, "the start is over", |app| !app.is_busy());
    let row = |harness: &Harness<'_, App>| {
        let mut rows = harness.query_all_by_label_contains("Opening the project");
        rows.next().is_some()
    };

    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    let opening = "task.open_project".to_owned();
    let started = Instant::now();
    while !harness.state().running_tasks().contains(&opening) {
        harness.step();
        assert!(started.elapsed() < PATIENCE, "the project is opened");
        std::thread::sleep(Duration::from_millis(1));
    }
    gate.wait_for_arrival();
    let mut without = 0;
    while !row(&harness) {
        without += 1;
        assert!(without < 20, "a task that goes on gets its row");
        harness.step();
        let wake = harness.output().viewport_output.get(&ViewportId::ROOT);
        let wake = wake.map(|viewport| viewport.repaint_delay);
        assert!(
            row(&harness) || wake.is_some_and(|wake| wake <= options.task_rows_after),
            "the window comes back for the row by itself: {wake:?}"
        );
    }
    assert!(without >= 2, "it had one at once: {without}");
    gate.open();
    settle(&mut harness, "the task ends", |app| !app.is_busy());
    assert!(!row(&harness));
}

#[test]
fn a_slow_core_never_holds_up_a_frame_and_can_be_cancelled() {
    let scratch = scratch_folder("slow");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    // The core holds the project at a gate that only this test opens: as long as it is
    // shut, the core is known to be at work. A frame that waited for the core would not
    // come back before the gate gives up after `PATIENCE`.
    let (core, gate) = GatedCore::new(core);
    let mut harness = harness(services_of(core, &scratch), WIDE);
    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    harness.run();
    gate.wait_for_arrival();

    // Frames go on while the core works.
    for _ in 0..20 {
        harness.step();
    }
    assert!(!gate.gave_up(), "a frame waited for the core");
    assert!(gate.is_holding(), "the core is still at work");
    assert!(harness.state().state().project.is_none(), "still opening");
    assert!(
        harness
            .query_all_by_label_contains("Opening the project")
            .next()
            .is_some(),
        "the task shows in the status bar"
    );
    harness.get_by_role(Role::ProgressIndicator).rect();

    // Input works while the core works: the palette opens, takes text and closes.
    harness.key_press_modifiers(Modifiers::CTRL, Key::K);
    harness.run();
    assert!(
        harness.state().state().dialogs.contains(&Dialog::Palette),
        "Ctrl+K opens the palette while the core works"
    );
    harness.get_by_role(Role::TextInput).type_text("library");
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Go to Library Ctrl+6");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(
        !harness.state().state().dialogs.contains(&Dialog::Palette),
        "Escape closes the palette while the core works"
    );

    // The cancel arrives while the core still works.
    harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    harness.run();
    assert!(
        harness
            .query_all_by_label_contains("Cancelling")
            .next()
            .is_some()
    );
    assert!(gate.is_holding(), "the core is still at work");
    assert!(!gate.gave_up(), "a frame waited for the core");

    gate.open();
    settle(&mut harness, "the task ends", |app| !app.is_busy());
    assert!(
        harness.state().state().project.is_none(),
        "a cancelled project is not opened"
    );
}

/// Measures how long each frame takes by the wall clock while a slow core works, prints the
/// numbers and holds them against [`FRAME_BUDGET`].
#[test]
#[ignore = "measures time with the wall clock, which depends on the load of the machine; \
            run it alone with `--ignored --nocapture` to see the numbers"]
fn frames_stay_short_while_a_slow_core_works() {
    let scratch = scratch_folder("frame-time");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::from_secs(2));
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    // The core takes two seconds to open; nothing ends and wakes the window meanwhile.
    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    harness.run();

    let mut times = Vec::with_capacity(20);
    for _ in 0..20 {
        let started = Instant::now();
        harness.step();
        times.push(started.elapsed());
    }
    assert!(harness.state().state().project.is_none(), "still opening");
    let slowest = times.iter().copied().max().unwrap_or_default();
    let total: Duration = times.iter().sum();
    println!(
        "20 frames while the core worked: slowest {slowest:?}, mean {:?}, budget {FRAME_BUDGET:?}",
        total / 20
    );
    println!("each frame: {times:?}");
    assert!(
        slowest < FRAME_BUDGET,
        "a frame took {slowest:?} while the core worked"
    );
}

/// A source of components that counts every call.
#[derive(Debug, Default)]
struct Spy {
    calls: AtomicUsize,
}

impl Source for Spy {
    fn open_catalog(&self) -> Result<Download, SourceError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(SourceError::NotFound {
            what: "spy".to_owned(),
        })
    }

    fn open_file(&self, _entry: &Entry, _file: &FileSpec) -> Result<Download, SourceError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(SourceError::NotFound {
            what: "spy".to_owned(),
        })
    }
}

#[test]
fn the_window_opens_no_connection_by_itself() {
    let scratch = scratch_folder("offline");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let spy = Arc::new(Spy::default());
    let services = services(core, &scratch).with_components(spy.clone());
    let mut harness = harness(services, WIDE);
    common::open_project(&mut harness);
    for key in [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
    ] {
        press(&mut harness, Modifiers::CTRL, key);
    }
    press(&mut harness, Modifiers::CTRL, Key::K);
    // The area in front may have a text field of its own; the palette's has the focus.
    harness
        .query_all_by_role(Role::TextInput)
        .find(|field| field.accesskit_node().is_focused())
        .expect("the field of the palette has the focus")
        .type_text("components");
    harness.run();
    press(&mut harness, Modifiers::NONE, Key::Enter);
    // The command shows the components in the library, from the list built into EasyLabs.
    let started = Instant::now();
    while harness
        .query_all_by_label_contains("List built into EasyLabs")
        .next()
        .is_none()
    {
        assert!(started.elapsed() < PATIENCE, "the components are shown");
        harness.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    common::wait_until_idle(&mut harness);
    assert_eq!(spy.calls.load(Ordering::SeqCst), 0);
    let told = common::told_with_the_status_bar(&harness);
    assert!(told.starts_with("Offline"), "{told}");
}

#[test]
fn the_command_line_of_the_last_action_can_be_copied() {
    let scratch = scratch_folder("command");
    save_settings(&scratch, |settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    let core = Arc::new(
        FakeCore::builder()
            .command(CommandSpec {
                id: "runs".to_owned(),
                level: CommandLevel::Read,
                title: "Runs".to_owned(),
                summary: "Lists the runs.".to_owned(),
                arguments: Vec::new(),
            })
            .build(),
    );
    let mut harness = harness(services(core, &scratch), WIDE);
    common::wait_until_idle(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num5);
    assert_eq!(
        harness.state().command_line().as_deref(),
        Some("easylabs runs")
    );
    harness.get_by_label("Command line");
    harness.get_by_role_and_label(Role::Button, "Copy").click();
    let wanted = OutputCommand::CopyText("easylabs runs".to_owned());
    let mut copied = false;
    for _ in 0..4 {
        harness.step();
        copied |= harness.output().platform_output.commands.contains(&wanted);
    }
    assert!(copied, "the line went to the clipboard");
    harness.run();
    assert!(
        harness
            .query_all_by_label("Copied to the clipboard.")
            .next()
            .is_some()
    );
}

#[test]
fn without_a_system_dialog_the_folder_is_asked_for_in_the_window() {
    let scratch = scratch_folder("prompt");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let core: Arc<dyn Core> = core;
    let services = Services::new(core, common::home(&scratch))
        .with_files(Arc::new(PromptFileDialogs::default()))
        .with_fonts(Arc::new(NoFonts));
    let mut harness = harness(services, WIDE);
    // The task waits for the answer, so the window does not become idle: wait for the
    // question instead. The window was woken for it before it could take it.
    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    let started = Instant::now();
    loop {
        harness.step();
        if harness
            .query_by_role_and_label(Role::Dialog, "Choose a project folder")
            .is_some()
        {
            break;
        }
        assert!(started.elapsed() < common::PATIENCE, "no question appeared");
        std::thread::sleep(Duration::from_millis(5));
    }
    harness.run();
    let folder = project_folder(&scratch).display().to_string();
    harness.get_by_role(Role::TextInput).type_text(&folder);
    harness.run();
    // The answer that changes nothing stands first.
    let question = harness.get_by_role_and_label(Role::Dialog, "Choose a project folder");
    let cancel = question
        .get_by_role_and_label(Role::Button, "Cancel")
        .rect();
    let open = question.get_by_role_and_label(Role::Button, "Open").rect();
    assert!(cancel.right() <= open.left(), "{cancel:?} {open:?}");
    harness.get_by_role_and_label(Role::Button, "Open").click();
    settle(&mut harness, "the project opens and its work ends", |app| {
        app.state().project.is_some() && !app.is_busy()
    });
}

#[test]
fn a_question_for_a_path_wakes_the_window_before_it_can_be_taken() {
    // The waker holds the asking task until the test lets it go, so that the moment
    // between the question and its wake can be looked at.
    let queue = Arc::new(PromptQueue::default());
    let (entered, wake_begun) = mpsc::channel::<()>();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    queue.set_waker(Arc::new(move || {
        let _ = entered.send(());
        let _ = released.lock().unwrap().recv_timeout(common::PATIENCE);
    }));
    let asking = Arc::clone(&queue);
    let task = std::thread::spawn(move || asking.ask("Choose a project folder", true));
    wake_begun.recv_timeout(common::PATIENCE).unwrap();

    let taking = Arc::clone(&queue);
    let (taken, was_taken) = mpsc::channel::<()>();
    let window = std::thread::spawn(move || {
        let prompt = taking.take();
        let _ = taken.send(());
        prompt
    });
    // Only an early take ends this wait; while the wake is under way, none can come.
    assert!(
        was_taken.recv_timeout(Duration::from_millis(200)).is_err(),
        "the window took the question before it was woken for it"
    );
    release.send(()).unwrap();
    let prompt = window
        .join()
        .unwrap()
        .expect("the question waits once the wake has gone out");
    assert_eq!(prompt.title, "Choose a project folder");
    assert!(prompt.folder);
    prompt.answer(None);
    assert_eq!(task.join().unwrap(), None);
}

/// An area that has every frame drawn twice, as a dialog does that knows its size only then, and
/// counts how often it is told to look at its background work.
struct DrawnTwice(Arc<AtomicUsize>);

impl AreaView for DrawnTwice {
    fn area(&self) -> Area {
        Area::Compare
    }

    fn update(&mut self, _: &mut AreaContext<'_>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn pane_ui(&mut self, _: &mut egui::Ui, _: PaneKind, _: &mut AreaContext<'_>) {}

    fn overlay_ui(&mut self, window: &egui::Context, _: &mut AreaContext<'_>) {
        if window.current_pass_index() == 0 {
            window.request_discard("the test asks for it");
        }
    }
}

/// The second drawing of a frame has the time of the first. That is no sign of a covered window,
/// whose work is done besides drawing.
#[test]
fn a_frame_drawn_twice_does_its_work_once_each_time() {
    let scratch = scratch_folder("drawn-twice");
    save_settings(&scratch, |_| {});
    let looks = Arc::new(AtomicUsize::new(0));
    let areas = Areas::standard().with(Box::new(DrawnTwice(Arc::clone(&looks))));
    let services = services(fake_core(Duration::ZERO), &scratch);
    let options = AppOptions {
        reduce_motion: true,
        ..AppOptions::default()
    };
    let mut harness = harness_with_options(services, areas, WIDE, options);
    settle(&mut harness, "the start is over", |app| !app.is_busy());
    for _ in 0..3 {
        // The program says what time it is; a test leaves it to every drawing to move it on.
        let now = harness.ctx.input(|input| input.time);
        harness.input_mut().time = Some(now + 1.0);
        let before = looks.load(Ordering::SeqCst);
        harness.step();
        assert_eq!(looks.load(Ordering::SeqCst) - before, 2);
    }
}
