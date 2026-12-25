//! The check for a newer version of EasyLabs and its small window "Updates".
//!
//! A check runs only after a click on "Check for updates" (menu "View" or settings), or once
//! at start when the person switched that on. It runs as a background task; the window
//! shows that EasyLabs is asking, with a way to cancel, and then the answer: up to date, a
//! newer version, or a calm message. Whoever has to load that version themselves, or gets no
//! answer, finds its download page there: "Open download page" hands the page of the releases
//! to the opener of the window, which shows it in the browser. That page is fixed by the address
//! of the program; nothing the answer said is part of it.
//!
//! Where EasyLabs knows our signature and can put a newer version in its own place
//! ([`SelfUpdate`]), the check also loads the small text that was signed about that version.
//! The window shows what this text says and nothing of the list, and "Update now" instead of
//! the page, which is there only for the rest of a text that was shortened. Only that second
//! click loads a program. The window says how far it is, and closes EasyLabs once the new version
//! lies ready, after the questions that come before every close. Whoever goes on working keeps the
//! version they have. The files are exchanged only if this window says that the new version is
//! ready when EasyLabs closes.
//!
//! About a newer version the window says what a person has to know to go on, and one button does
//! it. What changed, and where the version comes from, stands behind one line below that.
//!
//! A check at start opens no window. The status bar gets a button for a newer version, and a
//! click on it shows that version at once; "up to date", an address that is not set up and a
//! failure stay unsaid. A click while that check runs shows the window that asks.
//!
//! The window fits every size of the program's window: what it says scrolls, also with the page
//! keys, and its buttons stand below that, in view. Only where the screen leaves no room for a
//! few lines beside them (the largest scales of the interface in the smallest window) does the
//! whole window scroll, buttons included. A part that cannot wrap and is wider than the screen
//! (a heading of the kit at the largest text) scrolls sideways instead of pushing the window off
//! the screen.

mod offer;

use crate::areas::may_open_address;
use crate::self_update::Offer;
use crate::{GuiError, SelfUpdate, Services, UiTexts};
use easylabs_components::CancelSignal;
use easylabs_egui_kit::{
    CardContent, Severity, a11y, message_card, page, primary_button, progress_row, theme,
    window_head,
};
use easylabs_update::{
    CheckOptions, Finding, InstallError, NewRelease, Note, Prepared, ReleaseDate, ReleaseSource,
    Report, SystemClock, UpdateError, Version, check_with,
};
use easylabs_workbench::{
    CoreFailure, Msg, Progress, TaskHandle, TaskId, TaskPoll, TaskRunner, WbError,
};
use egui::accesskit::Role;
use egui::{
    Align2, Context, Id, Key, Label, LayerId, Modifiers, Order, RichText, ScrollArea, Ui,
    UiBuilder, Vec2, vec2,
};
use offer::Why;
use std::sync::Arc;

/// The width of the window.
const WIDTH: f32 = 440.0;

/// The most height of what the window says, on a screen with room for more: longer text
/// scrolls.
const BODY_HEIGHT: f32 = 460.0;

/// The least height of what the window says, on the smallest screen.
const BODY_LEAST: f32 = 48.0;

/// The height of the window besides what stands below its head (head, margins) before it was
/// drawn once and measured.
const CHROME_GUESS: f32 = 60.0;

/// The height of the gap and the buttons below what the window says before they were
/// drawn once and measured.
const TAIL_GUESS: f32 = 80.0;

/// Where the check is, and the update after it.
#[derive(Debug, Default)]
enum Phase {
    /// No window.
    #[default]
    Closed,
    /// Asking `host`.
    Checking {
        /// The host asked, for the person to see.
        host: String,
    },
    /// The answer.
    Answered(Result<Report, UpdateError>),
    /// A newer version that is ours.
    Offered(Box<Offer>),
    /// The list names this newer version, and EasyLabs does not take it.
    NotTaken(Version, Why),
    /// This version is loaded and checked.
    GettingReady(Version),
    /// This version lies ready and takes the place of this one as soon as EasyLabs closes.
    Ready(Version),
    /// An update did not happen.
    Failed(Why),
}

/// What the window frame does for the window "Updates".
#[derive(Debug, Default, PartialEq, Eq)]
pub struct UpdateOutcome {
    /// What to say to a screen reader.
    pub say: Option<String>,
    /// Whether EasyLabs is to close now, so that the new version can take its place.
    pub close: bool,
}

/// The check for updates and its window, held by the window frame between frames.
#[derive(Debug, Default)]
pub struct UpdateCheck {
    phase: Phase,
    task: Option<TaskHandle<Phase>>,
    /// The task that gets a newer version ready.
    getting_ready: Option<TaskHandle<Result<Prepared, InstallError>>>,
    /// How far that task said it is.
    progress: Option<Progress>,
    /// The version that lies ready, also while the window is closed: it is not loaded twice.
    ready: Option<Prepared>,
    /// Stops the running check at its next step: before it sends a request or reads more
    /// of an answer. The same for an update.
    stop: Option<CancelSignal>,
    /// Whether the running check was started at start, which shows only news.
    at_start: bool,
    /// The newer version the last answer named.
    newer: Option<Version>,
    /// What the check at start found, until a click shows it.
    found_at_start: Option<Phase>,
    opening: Option<TaskHandle<Result<(), GuiError>>>,
    /// The code why the download page could not be opened.
    open_failed: Option<String>,
    /// Whether the window puts the focus on its way on in the next frame.
    focus_pending: bool,
    /// The height of the window besides what stands below its head, as last drawn.
    chrome: Option<f32>,
    /// The height of the gap and the buttons below what the window says, as last drawn
    /// with the buttons in view, and which buttons they were. Measured only then: where the
    /// whole window scrolls, a part too wide for the screen widens the row of buttons, and
    /// a height measured there would flip the window back and forth.
    tail: Option<(Buttons, f32)>,
    /// The size of the window as last drawn. The window is placed by the size it had in
    /// the frame before, so a frame that changes it asks for one more.
    drawn: Option<Vec2>,
    /// The screen, scale and size of text the heights were measured on.
    look: Option<Look>,
}

/// How what the window says and its buttons share the height of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fit {
    /// What the window says scrolls within `body` points; the buttons stand below it, in
    /// view.
    Pinned { body: f32 },
    /// No room for that: everything scrolls within `height` points, buttons included.
    Whole { height: f32 },
}

/// What the height of the rest of the window depends on besides its content.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    screen: Vec2,
    pixels_per_point: f32,
    text: f32,
}

impl Look {
    fn of(ctx: &Context) -> Self {
        let text = ctx
            .global_style()
            .text_styles
            .get(&egui::TextStyle::Button)
            .map_or(0.0, |font| font.size);
        Self {
            screen: ctx.content_rect().size(),
            pixels_per_point: ctx.pixels_per_point(),
            text,
        }
    }
}

/// What the person did in the window this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Choice {
    cancel: bool,
    close: bool,
    retry: bool,
    open_page: bool,
    update: bool,
}

/// The buttons below what the window says. Closing is the cross in the head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Buttons {
    /// "Cancel".
    Cancel,
    /// "Open download page".
    News,
    /// "Update now".
    Update,
    /// "Update now" and "Not now", once the new version lies ready.
    Ready,
    /// "Try again".
    Retry,
    /// None.
    Nothing,
}

impl Buttons {
    /// The buttons below what the window says in `phase`.
    fn of(phase: &Phase) -> Self {
        match phase {
            Phase::Checking { .. } | Phase::GettingReady(_) => Self::Cancel,
            Phase::Answered(Ok(report)) if matches!(report.finding, Finding::Newer(_)) => {
                Self::News
            }
            // Only after a message that a click can cure is there something to try again.
            Phase::Answered(Err(error)) if error.may_pass() => Self::Retry,
            Phase::Offered(offer) if offer.by_hand.is_some() => Self::News,
            Phase::Offered(_) => Self::Update,
            Phase::Ready(_) => Self::Ready,
            Phase::NotTaken(_, why) | Phase::Failed(why) => why.buttons(),
            Phase::Closed | Phase::Answered(_) => Self::Nothing,
        }
    }
}

impl Phase {
    /// What the window shows for `report`. Where `update` knows our signature, only what was
    /// signed about a newer version counts, and nothing the list says of it.
    fn of(
        report: Result<Report, UpdateError>,
        update: Option<&SelfUpdate>,
        source: &ReleaseSource,
        stop: &CancelSignal,
    ) -> Self {
        let Ok(Report {
            finding: Finding::Newer(release),
            current,
            ..
        }) = &report
        else {
            return Self::Answered(report);
        };
        let offer = update.and_then(|it| it.offer(&release.version, current, source, stop));
        match offer {
            None => Self::Answered(report),
            Some(Ok(offer)) => Self::Offered(Box::new(offer)),
            // The way to the signed text failed, as the one to the list can.
            Some(Err(InstallError::Net(error))) => Self::Answered(Err(error)),
            Some(Err(why)) => Self::NotTaken(release.version.clone(), why.into()),
        }
    }

    /// The newer version it is about, if the person can have it.
    fn newer(&self) -> Option<&Version> {
        match self {
            Self::Answered(Ok(report)) => match &report.finding {
                Finding::Newer(release) => Some(&release.version),
                _ => None,
            },
            Self::Offered(offer) => Some(&offer.statement.version),
            _ => None,
        }
    }

    /// The first line of what the window says, also what a screen reader hears; none while
    /// something goes on. `current` is the version of EasyLabs.
    fn title(&self, texts: &UiTexts, current: &Version) -> Option<String> {
        let (key, version) = match self {
            Self::Closed | Self::Checking { .. } | Self::GettingReady(_) => return None,
            Self::Answered(report) => return Some(headline(texts, report)),
            Self::Offered(offer) => ("update.newer", &offer.statement.version),
            Self::NotTaken(version, _) => ("update.not_taken", version),
            Self::Ready(version) => ("update.ready", version),
            Self::Failed(_) => ("update.did_not_happen", current),
        };
        let version = version.to_string();
        Some(texts.format(key, &[("version", version.as_str())]))
    }
}

impl UpdateCheck {
    /// Starts a check: after a click (`at_start` false), or at start because the person
    /// switched that on. While the address of the program is not set up, nothing is sent;
    /// a click then shows why, and the start stays quiet. A check that runs already goes on;
    /// a click then shows that EasyLabs asks. What needs no question is shown at once.
    pub fn start(&mut self, tasks: &TaskRunner, services: &Services, at_start: bool) {
        if !at_start && self.shows_what_is_known() {
            self.focus_pending = true;
            return;
        }
        if self.task.is_some() {
            if !at_start {
                // A click while the start asks: show what is going on.
                self.at_start = false;
                if let (Phase::Closed, Ok(source)) = (&self.phase, &services.updates.source) {
                    self.phase = Phase::Checking {
                        host: source.host().to_owned(),
                    };
                }
                self.focus_pending = true;
            }
            return;
        }
        self.open_failed = None;
        let source = match &services.updates.source {
            Ok(source) => source.clone(),
            Err(error) => {
                if !at_start {
                    self.phase = Phase::Answered(Err(error.clone()));
                    self.focus_pending = true;
                }
                return;
            }
        };
        let transport = Arc::clone(&services.updates.transport);
        self.at_start = at_start;
        if !at_start {
            self.phase = Phase::Checking {
                host: source.host().to_owned(),
            };
            self.focus_pending = true;
        }
        let stop = CancelSignal::new();
        self.stop = Some(stop.clone());
        let current = services.version.clone();
        let update = services.self_update.clone();
        self.task = Some(
            tasks.spawn(Msg::new("task.check_updates"), true, move |task| {
                let report = check_with(
                    &source,
                    transport.as_ref(),
                    &current,
                    &options_for(&current),
                    &SystemClock,
                    &stop,
                );
                let found = Phase::of(report, update.as_deref(), &source, &stop);
                if task.is_cancelled() || stop.is_cancelled() {
                    return Err(WbError::Cancelled.into());
                }
                Ok(found)
            }),
        );
    }

    /// Shows what needs no question: the version that lies ready, what the start found, or the
    /// update that is under way. `false` if there is none of it.
    fn shows_what_is_known(&mut self) -> bool {
        if let Some(ready) = &self.ready {
            self.phase = Phase::Ready(ready.version().clone());
        } else if let Some(found) = self.found_at_start.take() {
            self.phase = found;
        } else {
            return self.getting_ready.is_some();
        }
        true
    }

    /// The newer version the last answer named, for the button of the status bar.
    pub fn newer(&self) -> Option<&Version> {
        self.newer.as_ref()
    }

    /// Says why the update did not happen that the program before this one made.
    pub fn tell(&mut self, note: &Note) {
        self.phase = Phase::Failed(note.into());
        self.focus_pending = true;
    }

    /// Gets the version on offer ready, after a click.
    fn get_ready(&mut self, tasks: &TaskRunner, services: &Services) {
        let (Phase::Offered(offer), Some(update), Ok(source)) = (
            &self.phase,
            services.self_update.clone(),
            services.updates.source.clone(),
        ) else {
            return;
        };
        let statement = offer.statement.clone();
        let current = services.version.clone();
        let stop = CancelSignal::new();
        self.stop = Some(stop.clone());
        self.phase = Phase::GettingReady(statement.version.clone());
        self.focus_pending = true;
        self.progress = None;
        self.getting_ready = Some(tasks.spawn(Msg::new("task.update"), true, move |task| {
            let prepared = update.prepare(&current, &statement, &source, &stop, &mut |progress| {
                offer::report(task, progress);
            });
            if task.is_cancelled() || stop.is_cancelled() {
                return Err(WbError::Cancelled.into());
            }
            Ok(prepared)
        }));
    }

    /// Looks once at the version that is got ready, without waiting. Once it lies ready, or it
    /// is clear why it does not, the window says so.
    fn poll_getting_ready(&mut self, texts: &UiTexts, current: &Version) -> UpdateOutcome {
        let Some(task) = &self.getting_ready else {
            return UpdateOutcome::default();
        };
        self.phase = match task.poll() {
            TaskPoll::Running(progress) => {
                self.progress = progress;
                return UpdateOutcome::default();
            }
            TaskPoll::Done(Ok(Ok(prepared))) => {
                let version = prepared.version().clone();
                self.ready = Some(prepared);
                Phase::Ready(version)
            }
            TaskPoll::Done(Ok(Err(why))) => Phase::Failed(why.into()),
            TaskPoll::Done(Err(failure)) => Phase::Failed(failure.into()),
            TaskPoll::Cancelled | TaskPoll::Collected => Phase::Closed,
        };
        self.getting_ready = None;
        self.stop = None;
        self.focus_pending = true;
        UpdateOutcome {
            say: self.phase.title(texts, current),
            close: matches!(self.phase, Phase::Ready(_)),
        }
    }

    /// Whether the window says that the new version takes the place of this one as soon as EasyLabs
    /// closes.
    pub fn follows(&self) -> bool {
        matches!(self.phase, Phase::Ready(_)) && self.ready.is_some()
    }

    /// The window of EasyLabs is closed. If this one said until then that the new version takes
    /// its place now, that is what happens.
    pub fn leave(&mut self, services: &Services) {
        if self.follows()
            && let Some(update) = &services.self_update
            && let Some(ready) = self.ready.take()
        {
            update.agree(ready);
        }
    }

    /// Looks at the running check and at the update once, without waiting. `current` is the
    /// version of EasyLabs.
    pub fn poll(&mut self, texts: &UiTexts, current: &Version) -> UpdateOutcome {
        let outcome = self.poll_getting_ready(texts, current);
        UpdateOutcome {
            say: self.poll_check(texts, current).or(outcome.say),
            close: outcome.close,
        }
    }

    /// Looks at the running check once. Returns what to announce to a screen reader when
    /// there is an answer.
    fn poll_check(&mut self, texts: &UiTexts, current: &Version) -> Option<String> {
        if let Some(opening) = &self.opening {
            match opening.poll() {
                TaskPoll::Running(_) => {}
                TaskPoll::Done(Ok(Err(error))) => {
                    self.open_failed = Some(error.code().to_owned());
                    self.opening = None;
                }
                TaskPoll::Done(Err(failure)) => {
                    self.open_failed = Some(failure.code.clone());
                    self.opening = None;
                }
                TaskPoll::Done(Ok(Ok(()))) | TaskPoll::Cancelled | TaskPoll::Collected => {
                    self.opening = None;
                }
            }
        }
        let task = self.task.as_ref()?;
        let found = match task.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(Ok(found)) => found,
            TaskPoll::Done(Err(failure)) => {
                self.task = None;
                self.stop = None;
                return self.failed_task(&failure);
            }
            TaskPoll::Cancelled | TaskPoll::Collected => {
                self.task = None;
                self.stop = None;
                return None;
            }
        };
        self.task = None;
        self.stop = None;
        // Without an answer, what an earlier one said still holds.
        if !matches!(found, Phase::Answered(Err(_))) {
            self.newer = found.newer().cloned();
        }
        let announcement = found.title(texts, current);
        if std::mem::take(&mut self.at_start) {
            // The start tells only about a newer version, and opens no window for it.
            found.newer()?;
            self.found_at_start = Some(found);
            return announcement;
        }
        self.phase = found;
        self.focus_pending = true;
        announcement
    }

    /// A task that failed in itself (not the check): a calm message, never at start.
    fn failed_task(&mut self, failure: &CoreFailure) -> Option<String> {
        if self.at_start || failure.is_cancelled() {
            self.at_start = false;
            return None;
        }
        self.phase = Phase::Answered(Err(UpdateError::ConnectionFailed {
            detail: easylabs_update::clean_line(&failure.message, 200).text,
        }));
        self.focus_pending = true;
        None
    }

    /// Cancels the task `id` if it is the running check or an update. Returns what to announce
    /// then.
    pub fn cancel_task(&mut self, id: TaskId, texts: &UiTexts) -> Option<String> {
        let check = self.task.as_ref().map(TaskHandle::id);
        let update = self.getting_ready.as_ref().map(TaskHandle::id);
        (check == Some(id) || update == Some(id)).then(|| self.cancel(texts))
    }

    /// Stops waiting for the running check or the update and closes the window. Neither sends a
    /// further request or reads more of an answer; a request already under way ends
    /// within the bounds of the transport, and its answer is not shown. Nothing of the new
    /// version stays. Returns what to announce.
    fn cancel(&mut self, texts: &UiTexts) -> String {
        if let Some(stop) = self.stop.take() {
            stop.cancel();
        }
        if let Some(task) = self.task.take() {
            task.cancel();
        }
        self.at_start = false;
        self.phase = Phase::Closed;
        let said = match self.getting_ready.take() {
            Some(update) => {
                update.cancel();
                "update.stopped"
            }
            None => "update.cancelled",
        };
        texts.text(said)
    }

    /// The Escape key, while the window is open: cancels a check or an update that runs, else
    /// closes the window. Returns what to announce.
    pub fn escape(&mut self, texts: &UiTexts) -> Option<String> {
        match self.phase {
            Phase::Closed => None,
            Phase::Checking { .. } | Phase::GettingReady(_) => Some(self.cancel(texts)),
            Phase::Answered(_)
            | Phase::Offered(_)
            | Phase::NotTaken(..)
            | Phase::Ready(_)
            | Phase::Failed(_) => {
                self.phase = Phase::Closed;
                self.open_failed = None;
                None
            }
        }
    }

    /// Whether the window is shown.
    pub fn is_open(&self) -> bool {
        !matches!(self.phase, Phase::Closed)
    }

    /// Draws the window, if it is open, and does what the person chose.
    pub fn ui(
        &mut self,
        ctx: &Context,
        texts: &UiTexts,
        tasks: &TaskRunner,
        services: &Services,
    ) -> UpdateOutcome {
        let mut outcome = UpdateOutcome::default();
        if !self.is_open() {
            return outcome;
        }
        let title = texts.text("update.title");
        let mut choice = Choice::default();
        let focus = std::mem::take(&mut self.focus_pending);
        // A new screen, scale or size of text: the rest of the window is measured anew.
        let look = Look::of(ctx);
        if self.look != Some(look) {
            self.look = Some(look);
            self.chrome = None;
            self.tail = None;
        }
        let buttons = Buttons::of(&self.phase);
        let fit = self.fit(ctx, buttons);
        let page = download_page(services);
        let source = services.updates.source.as_ref();
        let page = Page {
            address: page.as_deref().unwrap_or_default(),
            open_failed: self.open_failed.as_deref(),
            site: source.map_or("", ReleaseSource::site),
        };
        let phase = &self.phase;
        let facts = Facts {
            current: &services.version,
            progress: self.progress.as_ref(),
        };
        let close = texts.text("update.close");
        // How high what stands below the head was, and the gap and buttons below what it
        // says while they stood in view.
        let mut measured = None;
        let id = Id::unique("easylabs.update");
        let scroll = page_keys(ctx, id, fit);
        let beside = super::dim_behind(ctx, id);
        let shown = egui::Window::new(title.as_str())
            .id(id)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(WIDTH)
            .max_width(WIDTH)
            // As wide as it may be: a window narrowed by a small screen widens again with it.
            .min_width(WIDTH.min(look.screen.x))
            .show(ctx, |ui| {
                a11y::named_scope(ui, Role::Group, &title, None, |ui| {
                    let cross = window_head(ui, &title, &close);
                    // Where there is no button to go on with, and after a failure, the way out
                    // has the focus.
                    if focus && matches!(buttons, Buttons::Retry | Buttons::Nothing) {
                        cross.request_focus();
                    }
                    if cross.clicked() {
                        // While something goes on, closing stops it, as Escape does.
                        match buttons {
                            Buttons::Cancel => choice.cancel = true,
                            _ => choice.close = true,
                        }
                    }
                    let top = ui.cursor().top();
                    let tail = match fit {
                        Fit::Pinned { body: height } => {
                            let width = ui.available_width();
                            scrolled(height)
                                .id_salt("easylabs.update.body")
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    body(ui, texts, phase, page, facts, &mut choice);
                                    scroll_by(ui, scroll);
                                });
                            let below = ui.min_rect().bottom();
                            button_row(ui, width, texts, buttons, focus, &mut choice);
                            Some(ui.min_rect().bottom() - below)
                        }
                        Fit::Whole { height } => {
                            scrolled(height)
                                .id_salt("easylabs.update.whole")
                                .show(ui, |ui| {
                                    let width = ui.available_width();
                                    ui.set_width(width);
                                    body(ui, texts, phase, page, facts, &mut choice);
                                    button_row(ui, width, texts, buttons, focus, &mut choice);
                                    scroll_by(ui, scroll);
                                });
                            None
                        }
                    };
                    measured = Some((ui.min_rect().bottom() - top, tail));
                });
            });
        if let Some(window) = shown {
            let rect = window.response.rect;
            let mut unsettled = self
                .drawn
                .is_none_or(|known| (known - rect.size()).length() > 0.5);
            self.drawn = Some(rect.size());
            if let Some((content, tail)) = measured {
                // The window is as high as what it holds below its head, its head and margins.
                let chrome = (rect.height() - content).max(0.0);
                unsettled |= self.chrome.is_none_or(|known| (known - chrome).abs() > 0.5);
                self.chrome = Some(chrome);
                if let Some(tail) = tail {
                    unsettled |= self
                        .tail
                        .is_none_or(|(kind, known)| kind != buttons || (known - tail).abs() > 0.5);
                    self.tail = Some((buttons, tail));
                }
            }
            if unsettled {
                ctx.request_repaint();
            }
        }
        // Unlike the cross, a click beside the window stops nothing that goes on.
        choice.close |= beside && buttons != Buttons::Cancel;
        if choice.cancel {
            outcome.say = Some(self.cancel(texts));
            return outcome;
        }
        if choice.close {
            self.phase = Phase::Closed;
            self.open_failed = None;
        }
        if choice.retry {
            self.phase = Phase::Closed;
            self.start(tasks, services, false);
        }
        if choice.open_page {
            self.open_page(tasks, services);
        }
        if choice.update {
            // What lies ready only waits for EasyLabs to close.
            outcome.close = self.ready.is_some();
            self.get_ready(tasks, services);
        }
        outcome
    }

    /// How the window fits the screen with `buttons`: what it says gets what the screen
    /// leaves besides the rest of the window, at most [`BODY_HEIGHT`]. If that is less than
    /// [`BODY_LEAST`], the whole window scrolls, unless the buttons were not measured yet:
    /// then they are drawn in view once, to be measured.
    fn fit(&self, ctx: &Context, buttons: Buttons) -> Fit {
        let screen = ctx.content_rect().height();
        let chrome = self.chrome.unwrap_or(CHROME_GUESS);
        let tail = self
            .tail
            .and_then(|(kind, tail)| (kind == buttons).then_some(tail));
        // One point less, so that rounding never pushes the buttons out.
        let room = screen - chrome - tail.unwrap_or(TAIL_GUESS) - 1.0;
        if tail.is_none() || room >= BODY_LEAST {
            Fit::Pinned {
                body: room.clamp(BODY_LEAST, BODY_HEIGHT),
            }
        } else {
            Fit::Whole {
                height: (screen - chrome - 1.0).max(0.0),
            }
        }
    }

    /// Hands the page of the releases to the opener of the window, if it passes the checks
    /// every address of the window passes.
    fn open_page(&mut self, tasks: &TaskRunner, services: &Services) {
        let Some(page) = download_page(services) else {
            return;
        };
        self.open_failed = None;
        if !may_open_address(&page) {
            self.open_failed = Some("EL-UPDATE-002".to_owned());
            return;
        }
        let opener = Arc::clone(&services.opener);
        self.opening = Some(
            tasks.spawn(Msg::new("task.open_download_page"), false, move |_| {
                Ok(opener.open_web_page(&page))
            }),
        );
    }
}

impl Drop for UpdateCheck {
    /// A check or an update still running when the window frame goes stops at its next step.
    fn drop(&mut self) {
        if let Some(stop) = &self.stop {
            stop.cancel();
        }
    }
}

/// The page "Open download page" opens: that of the releases of the program, or `None`
/// while its address is not set up.
fn download_page(services: &Services) -> Option<String> {
    services
        .updates
        .source
        .as_ref()
        .ok()
        .map(ReleaseSource::releases_page)
}

/// The download page as the window shows it.
#[derive(Debug, Clone, Copy)]
struct Page<'a> {
    /// Its address; empty while the address of the program is not set up.
    address: &'a str,
    /// The code why it did not open after the last click.
    open_failed: Option<&'a str>,
    /// The host of the page and of the files of a release.
    site: &'a str,
}

/// What the window says about this EasyLabs.
#[derive(Debug, Clone, Copy)]
struct Facts<'a> {
    /// Its version.
    current: &'a Version,
    /// How far it is with getting a newer one ready.
    progress: Option<&'a Progress>,
}

/// Whether the answer of `report` covers only a part of the list, so that it cannot say
/// that this version is the newest.
fn partial(report: &Report) -> bool {
    report.coverage.may_go_on && !matches!(report.finding, Finding::Newer(_))
}

/// The first line of an answer, also what a screen reader hears.
fn headline(texts: &UiTexts, report: &Result<Report, UpdateError>) -> String {
    match report {
        Ok(report) => match &report.finding {
            Finding::UpToDate { .. } | Finding::Ahead { .. } if partial(report) => {
                texts.text("update.none_newer")
            }
            Finding::UpToDate { .. } => texts.text("update.up_to_date"),
            Finding::Newer(release) => {
                let version = release.version.to_string();
                texts.format("update.newer", &[("version", version.as_str())])
            }
            Finding::Ahead { .. } => texts.text("update.ahead"),
            Finding::NothingPublished => texts.text("update.nothing"),
            Finding::NoneThatCounts => texts.text("update.none_suitable"),
        },
        Err(UpdateError::NotSetUp) => texts.text("update.not_set_up"),
        Err(_) => texts.text("update.failed"),
    }
}

/// A part of the window that scrolls within `height` points, and sideways where something
/// in it cannot wrap; never higher, and lower only for less content.
fn scrolled(height: f32) -> ScrollArea {
    ScrollArea::both()
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, true])
}

/// How far the page keys scroll what the window `id` says in this frame, in points: down if it is
/// more than 0. Nothing in that text takes the focus, so Tab never leads to the end of a long one.
/// Whatever stands in front of the window has these keys, and so has a field in it a person marks
/// text in.
fn page_keys(ctx: &Context, id: Id, fit: Fit) -> Option<f32> {
    /// Further than any text reaches.
    const END: f32 = 1.0e9;
    let in_front = ctx.memory(|memory| memory.top_modal_layer());
    if in_front != Some(LayerId::new(Order::Middle, id)) || ctx.text_edit_focused() {
        return None;
    }
    let (Fit::Pinned { body: height } | Fit::Whole { height }) = fit;
    // The last line of a page is the first one of the next.
    let line = ctx.global_style().spacing.interact_size.y;
    let page = (height - line).max(line);
    let ways = [
        (Key::PageUp, -page),
        (Key::PageDown, page),
        (Key::Home, -END),
        (Key::End, END),
    ];
    let pressed = |key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    ways.into_iter()
        .find(|(key, _)| pressed(*key))
        .map(|(_, way)| way)
}

/// Scrolls the part of the window `ui` stands in by `way` points, as [`page_keys`] says it.
fn scroll_by(ui: &Ui, way: Option<f32>) {
    if let Some(way) = way {
        ui.scroll_with_delta(vec2(0.0, -way));
    }
}

/// A space of the size of the gap between parts of the window.
fn gap(ui: &mut Ui) {
    let space = theme(ui).metrics().gap_m;
    ui.add_space(space);
}

/// A button that takes the focus when `focus` is set.
fn focused_button(ui: &mut Ui, text: &str, primary: bool, focus: bool) -> bool {
    let response = if primary {
        primary_button(ui, text)
    } else {
        ui.button(text)
    };
    if focus {
        response.request_focus();
    }
    response.clicked()
}

/// What the window says in `phase`; [`Buttons::of`] tells what goes below it.
fn body(
    ui: &mut Ui,
    texts: &UiTexts,
    phase: &Phase,
    page: Page<'_>,
    facts: Facts<'_>,
    choice: &mut Choice,
) {
    // The same ids however the window scrolls: what a person opened stays open.
    let place = UiBuilder::new().scope_id(Id::unique("easylabs.update.said"));
    ui.scope_builder(place, |ui| {
        let title = phase.title(texts, facts.current).unwrap_or_default();
        match phase {
            Phase::Closed => {}
            Phase::Checking { host } => checking(ui, texts, host),
            Phase::Answered(Ok(report)) => answered(ui, texts, report, page),
            Phase::Answered(Err(error)) => failed(ui, texts, error, page, choice),
            Phase::Offered(it) => {
                offer::offered(ui, texts, &title, it, facts.current, page, choice);
            }
            Phase::GettingReady(version) => {
                offer::getting_ready(ui, texts, version, facts.progress);
            }
            Phase::Ready(_) => offer::ready(ui, texts, &title),
            Phase::NotTaken(_, why) | Phase::Failed(why) => {
                offer::stays(ui, texts, title, why, page);
            }
        }
    });
}

/// The gap and the buttons below what the window says, if it has any: side by side as long as
/// they fit in `width` points, and each never wider: a label too long wraps. The width is
/// given, not taken from the space left: a part above that is too wide for the window (and
/// scrolls sideways) widens that space.
fn button_row(
    ui: &mut Ui,
    width: f32,
    texts: &UiTexts,
    buttons: Buttons,
    focus: bool,
    choice: &mut Choice,
) {
    if buttons == Buttons::Nothing {
        return;
    }
    gap(ui);
    wrapping_row(ui, width, |ui| row(ui, texts, buttons, focus, choice));
}

/// `buttons` side by side as long as they fit in `width` points, each with a label that wraps.
fn wrapping_row(ui: &mut Ui, width: f32, buttons: impl FnOnce(&mut Ui)) {
    let layout = egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true);
    ui.allocate_ui_with_layout(vec2(width, 0.0), layout, |ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        buttons(ui);
    });
}

/// The buttons below what the window says; the first takes the focus when `focus` is set,
/// except after a failure, where the cross does.
fn row(ui: &mut Ui, texts: &UiTexts, buttons: Buttons, focus: bool, choice: &mut Choice) {
    match buttons {
        Buttons::Cancel => {
            // The cross may have cancelled already.
            choice.cancel |= focused_button(ui, &texts.text("update.cancel"), false, focus);
        }
        Buttons::News => {
            choice.open_page = focused_button(ui, &texts.text("update.open_page"), true, focus);
        }
        Buttons::Update => {
            choice.update = focused_button(ui, &texts.text("update.now"), true, focus);
        }
        Buttons::Ready => {
            choice.update = focused_button(ui, &texts.text("update.now"), true, focus);
            // The cross means the same, and may have closed already.
            choice.close |= focused_button(ui, &texts.text("update.later"), false, false);
        }
        Buttons::Retry => {
            choice.retry = focused_button(ui, &texts.text("update.retry"), true, false);
        }
        Buttons::Nothing => {}
    }
}

fn checking(ui: &mut Ui, texts: &UiTexts, host: &str) {
    // The row of progress of the kit: how long it takes is not known, so its bar rests and
    // a waiting window asks for no frames. The window's own button cancels.
    let label = texts.format("update.checking", &[("host", host)]);
    progress_row(ui, &label, None, false);
    page::hint(ui, &texts.text("update.checking_hint"));
}

fn answered(ui: &mut Ui, texts: &UiTexts, report: &Report, page: Page<'_>) {
    let current = report.current.to_string();
    page::heading(ui, &headline(texts, &Ok(report.clone())));
    let partial = partial(report);
    match &report.finding {
        Finding::UpToDate { .. } => {
            let key = if partial {
                "update.none_newer_text"
            } else {
                "update.up_to_date_text"
            };
            let line = texts.format(key, &[("current", current.as_str())]);
            ui.add(Label::new(line).wrap());
        }
        Finding::Ahead { latest } => {
            let latest = latest.to_string();
            let key = if partial {
                "update.ahead_partial_text"
            } else {
                "update.ahead_text"
            };
            let line = texts.format(
                key,
                &[("current", current.as_str()), ("latest", latest.as_str())],
            );
            ui.add(Label::new(line).wrap());
        }
        Finding::NothingPublished => {
            let line = texts.format("update.nothing_text", &[("current", current.as_str())]);
            ui.add(Label::new(line).wrap());
        }
        Finding::NoneThatCounts => {
            let line = texts.format(
                "update.none_suitable_text",
                &[("current", current.as_str())],
            );
            ui.add(Label::new(line).wrap());
            let key = if options_for(&report.current).include_prereleases {
                "update.left_out_pre"
            } else {
                "update.left_out"
            };
            ui.add(Label::new(texts.text(key)).wrap());
        }
        Finding::Newer(release) => newer(ui, texts, &report.current, release, page),
    }
    if partial {
        let count = report.coverage.entries.to_string();
        let line = texts.format("update.range", &[("count", count.as_str())]);
        ui.add(Label::new(RichText::new(line).weak()).wrap());
    }
    if report.skipped.invalid > 0 {
        let count = report.skipped.invalid.to_string();
        let line = texts.format("update.skipped", &[("count", count.as_str())]);
        ui.add(Label::new(RichText::new(line).weak()).wrap());
    }
}

/// A newer version that the person loads themselves, as the list of releases describes it.
fn newer(ui: &mut Ui, texts: &UiTexts, current: &Version, release: &NewRelease, page: Page<'_>) {
    version_here(ui, texts, current);
    what_changed(ui, texts, Some(page), |ui| {
        if let Some(title) = &release.title {
            page::subheading(ui, title);
        }
        if let Some(date) = release.date {
            let date = date_text(texts, date);
            let line = texts.format("update.released", &[("date", date.as_str())]);
            page::hint(ui, &line);
        }
        changes(ui, texts, &release.notes, release.notes_cut);
    });
}

/// Which version the person has.
fn version_here(ui: &mut Ui, texts: &UiTexts, current: &Version) {
    let current = current.to_string();
    let line = texts.format("update.newer_text", &[("current", current.as_str())]);
    ui.add(Label::new(line).wrap());
}

/// One line that opens what nobody has to know to go on: `add` says what changed in a newer
/// version. If the person loads that version from its `page`, the address stands there as well,
/// and in view once the page did not open.
fn what_changed(ui: &mut Ui, texts: &UiTexts, page: Option<Page<'_>>, add: impl FnOnce(&mut Ui)) {
    let not_opened = page.filter(|page| page.open_failed.is_some());
    if let Some(page) = not_opened {
        download(ui, texts, page, |_| {});
    }
    gap(ui);
    let title = texts.text("update.changes");
    page::fold(ui, "easylabs.update.changes", &title, false, |ui| {
        add(ui);
        if let Some(page) = page
            && not_opened.is_none()
        {
            download(ui, texts, page, |_| {});
        }
    });
}

/// What changed in a version, in its own words; `cut` says that they were shortened.
fn changes(ui: &mut Ui, texts: &UiTexts, text: &str, cut: bool) {
    if text.is_empty() {
        page::hint(ui, &texts.text("update.no_notes"));
        return;
    }
    // They scroll with the rest of what the window says.
    notes(ui, text);
    if cut {
        page::hint(ui, &texts.text("update.notes_cut"));
    }
}

/// The download page as text a person can copy, with `button` below its address, and what
/// became of the last click.
fn download(ui: &mut Ui, texts: &UiTexts, page: Page<'_>, button: impl FnOnce(&mut Ui)) {
    gap(ui);
    page::subheading(ui, &texts.text("update.page"));
    ui.add(Label::new(RichText::new(page.address).monospace()).wrap());
    button(ui);
    match page.open_failed {
        None => page::hint(ui, &texts.text("update.page_hint")),
        Some(code) => {
            let line = texts.format("update.page_failed", &[("code", code)]);
            ui.add(Label::new(line).wrap());
        }
    }
}

/// The download page with a button of its own, at most `width` points wide. Where that page is
/// the way on, its button stands below what the window says instead.
fn page_with_button(ui: &mut Ui, texts: &UiTexts, page: Page<'_>, width: f32, choice: &mut Choice) {
    download(ui, texts, page, |ui| {
        wrapping_row(ui, width, |ui| {
            choice.open_page = focused_button(ui, &texts.text("update.open_page"), false, false);
        });
    });
}

/// The notes of a release: the words as they came, cleaned, without the marks of Markdown and
/// HTML around them. Nothing in them is a link, and only the heading of a part looks like one.
fn notes(ui: &mut Ui, notes: &str) {
    let mut plain = String::new();
    for line in notes.lines() {
        let line = readable(line);
        if let Some(heading) = heading_of(&line) {
            lines(ui, &mut plain);
            page::subheading(ui, heading);
        } else {
            plain.push_str(&line);
            plain.push('\n');
        }
    }
    lines(ui, &mut plain);
}

/// `line` of the notes as words: a link is its words, the tags of HTML that only shape text and
/// the marks of bold and code go, and what they hold stays; a list point gets a dot. A bracket
/// without its other half stays, so that no word is lost.
fn readable(line: &str) -> String {
    let words = line.trim_start();
    let indent = &line[..line.len() - words.len()];
    let (point, words) = match words
        .strip_prefix("- ")
        .or_else(|| words.strip_prefix("* "))
    {
        Some(words) => ("• ", words),
        None => ("", words),
    };
    let words = without_tags(&without_links(words))
        .replace("**", "")
        .replace('`', "");
    format!("{indent}{point}{words}")
}

/// `text` with each link "[words](address)" as its words alone.
fn without_links(text: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.split_once("](").and_then(|(words, address)| {
            let plain = !words.contains(['[', ']']);
            let end = closing(address)?;
            plain.then(|| (words, &address[end + 1..]))
        });
        match link {
            Some((words, behind)) => {
                shown.push_str(&rest[..open]);
                shown.push_str(words);
                rest = behind;
            }
            None => {
                shown.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    shown.push_str(rest);
    shown
}

/// Where the bracket closes the address that starts `text`; it may hold brackets of its own.
fn closing(text: &str) -> Option<usize> {
    let mut open = 0_usize;
    for (at, letter) in text.char_indices() {
        match letter {
            '(' => open += 1,
            ')' if open == 0 => return Some(at),
            ')' => open -= 1,
            _ => {}
        }
    }
    None
}

/// The tags of HTML that only shape text. Anything else between angle brackets, such as the
/// name of a type in a sentence about code, stays as it is.
const SHAPING_TAGS: [&str; 16] = [
    "b", "br", "code", "details", "em", "i", "kbd", "li", "ol", "p", "s", "strong", "sub",
    "summary", "sup", "ul",
];

/// `text` without its [`SHAPING_TAGS`].
fn without_tags(text: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let behind = after.split_once('>').and_then(|(tag, behind)| {
            let name = tag.strip_prefix('/').unwrap_or(tag);
            let name = name.trim_end_matches('/').trim_end();
            let shaping = SHAPING_TAGS
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known));
            shaping.then_some(behind)
        });
        match behind {
            Some(behind) => {
                shown.push_str(&rest[..open]);
                rest = behind;
            }
            None => {
                shown.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    shown.push_str(rest);
    shown
}

/// Shows the lines collected in `plain`, if there are any, and forgets them.
fn lines(ui: &mut Ui, plain: &mut String) {
    let shown = plain.trim_matches('\n');
    if !shown.is_empty() {
        ui.add(Label::new(shown).wrap());
    }
    plain.clear();
}

/// The words of `line` if it is the heading of a part, as Markdown writes it.
fn heading_of(line: &str) -> Option<&str> {
    let words = line.trim_start_matches('#');
    let marks = line.len() - words.len();
    ((1..=6).contains(&marks) && words.starts_with(' ')).then(|| words.trim())
}

/// Why there is no answer, and the way to the download page without one. That page is not
/// offered while the address of the program is not set up: there is none then.
fn failed(ui: &mut Ui, texts: &UiTexts, error: &UpdateError, page: Page<'_>, choice: &mut Choice) {
    // Before the card: a part of it that is too wide would widen the space left.
    let width = ui.available_width();
    let code = error.code();
    let fields = error.fields();
    let given: Vec<(&str, &str)> = fields
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    let explanation = texts.general().explain(code, &given);
    let set_up = !error.may_pass();
    let severity = if set_up {
        Severity::Info
    } else {
        Severity::Warning
    };
    // "Try again" stands with "Close" below the card, with the other buttons of the window.
    let content = CardContent {
        severity,
        title: headline(texts, &Err(error.clone())),
        what: explanation.what,
        why: explanation.why,
        fix: explanation.fix,
        code: code.to_owned(),
        technical: error.to_string(),
        actions: Vec::new(),
    };
    message_card(ui, &content);
    if page.address.is_empty() {
        return;
    }
    page_with_button(ui, texts, page, width, choice);
}

/// The day in the form of the language of `texts`.
fn date_text(texts: &UiTexts, date: ReleaseDate) -> String {
    let year = format!("{:04}", date.year);
    let month = format!("{:02}", date.month);
    let day = format!("{:02}", date.day);
    texts.format(
        "update.date",
        &[
            ("year", year.as_str()),
            ("month", month.as_str()),
            ("day", day.as_str()),
        ],
    )
}

/// What a check of the version `current` counts. Drafts never count. Pre-releases count
/// only while this program is a pre-release itself: a finished version is never offered a
/// pre-release, and a pre-release learns of the next one (otherwise it would never be up to
/// date).
fn options_for(current: &Version) -> CheckOptions {
    CheckOptions {
        include_prereleases: current.is_prerelease(),
        ..CheckOptions::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_pre_release_counts_pre_releases() {
        let finished = Version::parse("1.0.0").unwrap();
        assert!(!options_for(&finished).include_prereleases);
        let early = Version::parse("1.1.0-rc.1").unwrap();
        assert!(options_for(&early).include_prereleases);
        assert!(!CheckOptions::default().include_prereleases);
    }

    #[test]
    fn the_notes_are_shown_as_words_without_their_marks() {
        for (line, shown) in [
            (
                "- [Click](https://elsewhere.example) <b>me</b>",
                "• Click me",
            ),
            (
                "* See [the page](https://elsewhere.example/a_(b)) now",
                "• See the page now",
            ),
            ("  - **Faster** `train` step<br/>", "  • Faster train step"),
            ("## <em>Changes</em>", "## Changes"),
            // Nothing that might be words goes: a bracket without its other half, a type.
            ("[1] and [open a < b", "[1] and [open a < b"),
            ("Vec<String> stays", "Vec<String> stays"),
        ] {
            assert_eq!(readable(line), shown, "{line}");
        }
    }
}
