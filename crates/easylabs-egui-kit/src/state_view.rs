//! What an area shows while it has nothing to show, is loading, or has failed.

use crate::empty_state::empty_place;
use crate::message_card::card;
use crate::{CardContent, a11y, primary_button, progress_row};
use egui::accesskit::Role as A11yRole;
use egui::{Context, Id, InnerResponse, Response, Ui};
use std::time::Duration;

/// The state of an area that has no content to show yet. Texts come translated.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewState<'a> {
    /// There is nothing yet: say so, say what to do, and offer the way.
    Empty {
        /// One line: what is missing.
        title: &'a str,
        /// What to do about it.
        hint: &'a str,
        /// The label of the button that does it, if there is one.
        action: Option<&'a str>,
    },
    /// Something is read so that it can be shown. The view says so only once that takes longer
    /// than a moment ([`set_loading_delay`]); until then it is empty and takes the same room.
    Loading {
        /// What is loading.
        label: &'a str,
        /// How far, from 0 to 1, if known.
        progress: Option<f32>,
        /// Whether a cancel button is offered.
        cancel: bool,
    },
    /// Something the person has just asked for goes on. It shows at once, because it answers
    /// their click.
    Working {
        /// What goes on.
        label: &'a str,
        /// How far, from 0 to 1, if known.
        progress: Option<f32>,
        /// Whether a cancel button is offered.
        cancel: bool,
    },
    /// Loading failed: the message card says what, why and what to do.
    Error(&'a CardContent),
}

/// What happened in a state view this frame.
#[derive(Debug, Clone)]
pub struct StateResponse {
    /// The action of the empty state was chosen.
    pub action: bool,
    /// The button of that action, for example to give it the keyboard focus.
    pub action_button: Option<Response>,
    /// Cancel was chosen while something loads or goes on.
    pub cancel: bool,
    /// The action of the error card that was chosen.
    pub card_action: Option<usize>,
    /// The response of the whole view.
    pub response: Response,
}

/// The key of the delay in the data of the context.
fn delay_key() -> Id {
    Id::unique("easylabs_egui_kit.loading_delay")
}

/// Sets how long something loads before [`ViewState::Loading`] says so. Most of it is there
/// within a moment, and a line with a bar that comes and goes again is seen as a flash. Unless
/// this is set, loading shows at once.
pub fn set_loading_delay(ctx: &Context, delay: Duration) {
    ctx.data_mut(|data| data.insert_temp(delay_key(), delay));
}

/// Shows `state`. Each state is one named group for assistive technology: the empty state named
/// by its title and described by its hint, what loads or goes on named by its label, the error
/// by the title of its card. The empty state looks like an [`empty_state`](crate::empty_state())
/// without a picture.
pub fn state_view(ui: &mut Ui, state: ViewState<'_>) -> StateResponse {
    let mut result = StateResponse {
        action: false,
        action_button: None,
        cancel: false,
        card_action: None,
        response: ui.response(),
    };
    result.response = match state {
        ViewState::Empty {
            title,
            hint,
            action,
        } => {
            let shown = empty_place(ui, None, title, hint, |ui| {
                action.map(|action| primary_button(ui, action))
            });
            result.action = shown.inner.as_ref().is_some_and(Response::clicked);
            result.action_button = shown.inner;
            shown.response
        }
        ViewState::Loading {
            label,
            progress,
            cancel,
        } => {
            let hidden = began_just_now(ui);
            let shown = waiting(ui, label, progress, cancel, hidden);
            result.cancel = shown.inner;
            shown.response
        }
        ViewState::Working {
            label,
            progress,
            cancel,
        } => {
            let shown = waiting(ui, label, progress, cancel, false);
            result.cancel = shown.inner;
            shown.response
        }
        ViewState::Error(content) => {
            let shown = card(ui, content, true);
            result.card_action = shown.inner;
            shown.response
        }
    };
    result
}

/// What loads or goes on, as one group named `label`; returns whether cancel was chosen. With
/// `hidden` it only takes its room.
fn waiting(
    ui: &mut Ui,
    label: &str,
    progress: Option<f32>,
    cancel: bool,
    hidden: bool,
) -> InnerResponse<bool> {
    a11y::named_scope(ui, A11yRole::Group, label, None, |ui| {
        if hidden {
            ui.set_invisible();
        }
        progress_row(ui, label, progress, cancel)
    })
}

/// Since when a place of the window waits for something that loads.
#[derive(Debug, Clone, Copy)]
struct Wait {
    /// The time of its first frame.
    since: f64,
    /// The number of its last frame.
    frame: u64,
}

/// Whether what loads at the place of `ui` began less than the moment of
/// [`set_loading_delay`] ago. The window is then drawn again by itself when that is over.
///
/// Only the place counts, not the label: a label may say how far it is and change all the time.
fn began_just_now(ui: &Ui) -> bool {
    let ctx = ui.ctx();
    let delay: Duration = ctx
        .data(|data| data.get_temp(delay_key()))
        .unwrap_or_default();
    if delay.is_zero() {
        return false;
    }
    let id = ui.scope_id().with("easylabs.loading");
    let now = ctx.input(|input| input.time);
    let frame = ctx.cumulative_frame_nr();
    let since = ctx.data_mut(|data| {
        let begun = Wait { since: now, frame };
        let wait = data.get_temp_mut_or_insert_with(id, || begun);
        if frame > wait.frame + 1 {
            // Something else was shown in between: this is another wait.
            *wait = begun;
        }
        wait.frame = frame;
        wait.since
    });
    let left = since + delay.as_secs_f64() - now;
    if left <= 0.0 {
        return false;
    }
    ctx.request_repaint_after(Duration::from_secs_f64(left));
    true
}
