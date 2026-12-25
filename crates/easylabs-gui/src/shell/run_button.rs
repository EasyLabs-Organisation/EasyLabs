//! The run that goes on, in the header: how far it is, and the way to it.

use super::{Intent, button_width};
use crate::{RunBadge, UiTexts};
use easylabs_egui_kit::{Icon, a11y, icon_button, progress_bar, theme};
use easylabs_workbench::{ActionId, Area};
use egui::accesskit::Role;
use egui::{Atom, Button, IdSalt, Label, RichText, Ui, vec2};

/// The width of the bar that shows how far the run is.
const BAR_WIDTH: f32 = 80.0;

/// The room kept for a run in the header: the least of it, for how far it is alone, and what all
/// of it takes.
pub(super) fn rooms(ui: &Ui, texts: &UiTexts) -> (f32, f32) {
    let (whole, short) = how_far(texts, 1.0);
    let least = button_width(ui, &short, false);
    (least, button_width(ui, &whole, false) + bar_room(ui))
}

/// The room of the bar with the gap behind it.
fn bar_room(ui: &Ui) -> f32 {
    BAR_WIDTH + ui.spacing().icon_spacing
}

/// How far a run is, from 0 to 1, in whole percent: with the word for it, and alone. It is never
/// said to be further than it is.
fn how_far(texts: &UiTexts, progress: f32) -> (String, String) {
    // The little more makes up for 0.29 being a hair less than 29 hundredths.
    let percent = (progress.clamp(0.0, 1.0) * 100.0 + 0.001)
        .floor()
        .to_string();
    let values = [("percent", percent.as_str())];
    (
        texts.format("shell.training_percent", &values),
        texts.format("shell.percent", &values),
    )
}

/// Draws the button of `run`, at most `room` wide: a bar and how far it is. Where they have no
/// room the number stays alone; it is never cut, for half of a number says something else. The
/// whole line, with the name of the run and its steps, shows under the pointer and is told to a
/// screen reader.
pub(super) fn run_button(
    ui: &mut Ui,
    texts: &UiTexts,
    run: &RunBadge,
    room: f32,
    intents: &mut Vec<Intent>,
) {
    // Before the first step nobody knows how many there will be.
    let (name, short) = match run.progress {
        Some(progress) => how_far(texts, progress),
        None => (texts.text("shell.training_runs"), run.short.clone()),
    };
    let bar = run.progress.is_some();
    let beside = if bar { bar_room(ui) } else { 0.0 };
    let fits = |text: &str, beside: f32| button_width(ui, text, false) + beside <= room;
    let (text, bar) = if fits(&name, beside) {
        (Some(name.as_str()), bar)
    } else if fits(&short, beside) {
        (Some(short.as_str()), bar)
    } else {
        (fits(&short, 0.0).then_some(short.as_str()), false)
    };
    let status = texts.text("shell.run_badge");
    let button = a11y::named_scope(ui, Role::Status, &status, Some(&run.text), |ui| {
        let Some(text) = text else {
            return icon_button(ui, Icon::Train, &name);
        };
        if !bar {
            return ui.add(Button::new(text).frame_when_inactive(false));
        }
        // The bar is the one every progress has, drawn where the button keeps room for it.
        let place = IdSalt::new("easylabs.header.run_bar");
        let size = vec2(BAR_WIDTH, theme(ui).metrics().progress_height);
        let button = Button::new((Atom::custom(place, size), text));
        let button = button.frame_when_inactive(false).atom_ui(ui);
        if let Some(rect) = button.rect(place) {
            ui.place(rect, |ui: &mut Ui| {
                progress_bar(ui, &name, run.progress, BAR_WIDTH)
            });
        }
        button.response
    });
    let button = button.inner;
    a11y::name(ui.ctx(), button.id, &name, Some(&run.text));
    let button = button.on_hover_ui(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.add(Label::new(run.text.as_str()));
        if let Some(technical) = &run.technical {
            ui.add(Label::new(RichText::new(technical.as_str()).weak()));
        }
    });
    if button.clicked() {
        intents.push(Intent::Run(ActionId::GoTo(Area::Train)));
    }
}
