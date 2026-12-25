//! The question before the window closes while the library installs or loads something.
//! Both can take hours, so the window does not wait for them; and both write beside what is
//! installed until they are complete, so breaking them off leaves nothing half that counts
//! as installed. The person decides, because the time spent is lost.

use super::{Library, handle, numbers, words::Words, work};
use crate::ShellRequest;
use crate::areas::AreaContext;
use crate::dialogs::{BreakOff, break_off_ui, run_question_id, take_forward};
use easylabs_workbench::{Progress, TaskId};
use egui::{Context, Id};

/// The most names the question lists; the rest are counted.
const LISTED: usize = 3;

/// Where the question stands.
#[derive(Debug, Default)]
pub(crate) struct Closing {
    /// Whether the question is on screen.
    asking: bool,
    /// Whether its safe answer takes the keyboard focus in the next frame.
    focus: bool,
    /// The installs and loads the person agreed to break off. The window does not ask about
    /// them again while they end.
    agreed: Vec<TaskId>,
}

/// An install or a load that goes on.
struct Load {
    task: TaskId,
    /// What it does, in the texts of the window.
    key: &'static str,
    name: String,
    /// How far it is in percent, if known.
    percent: Option<u64>,
}

/// How far a task is, rounded down, if it said how much there is to do.
fn percent(progress: Option<&Progress>) -> Option<u64> {
    let progress = progress?;
    let total = progress.total?;
    Some(numbers::percent(progress.done.min(total), total))
}

/// The installs and loads that go on and that the person has not agreed to break off.
fn open_loads(library: &Library, words: Option<&Words<'_>>) -> Vec<Load> {
    let installs = library.running.iter().filter_map(|running| {
        let work::Kind::Install { id } = &running.kind else {
            return None;
        };
        Some(Load {
            task: running.handle.id(),
            key: "library_task.install",
            name: handle::name_of(library, id, words),
            percent: percent(running.progress.as_ref()),
        })
    });
    let loads = library.models.loads().map(|(task, id, progress)| Load {
        task,
        key: "library_task.load",
        name: library.models.name_of(id),
        percent: percent(progress),
    });
    installs
        .chain(loads)
        .filter(|load| !library.closing.agreed.contains(&load.task))
        .collect()
}

/// Whether closing the window now would break off an install or a load that the person has
/// not agreed to break off.
pub(crate) fn holds_close(library: &Library) -> bool {
    !open_loads(library, None).is_empty()
}

/// Puts the question on screen.
pub(crate) fn ask(library: &mut Library) {
    if holds_close(library) {
        library.closing.asking = true;
        library.closing.focus = true;
    }
}

/// Whether the question is on screen.
pub(crate) fn asks(library: &Library) -> bool {
    library.closing.asking
}

/// Draws the question, if it is open, and does what the person answers.
pub(crate) fn question_ui(window: &Context, library: &mut Library, ctx: &mut AreaContext<'_>) {
    if !library.closing.asking {
        return;
    }
    let loads = open_loads(library, Words::new(ctx.texts).ok().as_ref());
    if loads.is_empty() {
        // Everything ended while the question was open: nothing is left to break off.
        library.closing.asking = false;
        ctx.request(ShellRequest::CloseWindow);
        return;
    }
    let focus = std::mem::take(&mut library.closing.focus);
    let forward = take_forward(window, run_question_id());
    match draw(window, ctx, &loads, focus || forward) {
        Some(true) => {
            library.closing.asking = false;
            for load in &loads {
                library.closing.agreed.push(load.task);
                if !handle::cancel(library, load.task) {
                    library.models.cancel(load.task);
                }
            }
            ctx.request(ShellRequest::CloseWindow);
        }
        Some(false) => library.closing.asking = false,
        None => {}
    }
}

/// The line of `load`: what it does and how far it is.
fn line(ctx: &AreaContext<'_>, load: &Load) -> String {
    let what = ctx.texts.format(load.key, &[("name", &load.name)]);
    let Some(percent) = load.percent else {
        return what;
    };
    ctx.texts.format(
        "loads_close.with_share",
        &[("what", &what), ("percent", &percent.to_string())],
    )
}

/// Draws the question about `loads`; the answer is that of [`break_off_ui`].
fn draw(window: &Context, ctx: &AreaContext<'_>, loads: &[Load], focus: bool) -> Option<bool> {
    let texts = ctx.texts;
    let mut lines: Vec<String> = loads
        .iter()
        .take(LISTED)
        .map(|load| line(ctx, load))
        .collect();
    if let Some(more) = loads.len().checked_sub(LISTED).filter(|more| *more > 0) {
        lines.push(texts.format("loads_close.more", &[("count", &more.to_string())]));
    }
    let question = BreakOff {
        id: Id::unique("easylabs.library.close"),
        title: texts.text("loads_close.title"),
        lines,
        note: texts.text("loads_close.note"),
        keep: texts.text("loads_close.keep"),
        stop: texts.text("loads_close.stop"),
    };
    break_off_ui(window, &question, focus)
}
