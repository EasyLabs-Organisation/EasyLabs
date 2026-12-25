//! What a run on preference pairs shows beside its loss: how often the model picks the
//! preferred answer before the training and now, side by side, and how that went step by
//! step.
//!
//! Before and now are always the pairs held out. How many pairs moved since the start is
//! named as what it is and never stands where a value from before the training would.

use super::chart::summary;
use super::curve::Curve;
use super::live::LiveRun;
use super::number::{percent, tenths};
use super::pair_measures::{HeldOut, PairMeasures};
use super::recipe::note;
use super::state::{ShownView, TrainState};
use super::text;
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::chart::{AxisTitles, chart_frame, chart_size, round_ticks};
use easylabs_egui_kit::theme::proportions::CHART_TICKS;
use easylabs_egui_kit::{Sign, a11y, page, progress_row, status_line, theme};
use easylabs_theme::Role;
use easylabs_workbench::Arrangement;
use egui::accesskit::Role as A11yRole;
use egui::{Align, Layout, Painter, Pos2, Rect, Shape, Stroke, TextStyle, Ui};

/// How many lines of body text wide each of two columns is at least.
const COLUMN_LINES: f32 = 9.0;
/// How many lines of body text are kept in view under the curve.
const LINES_BELOW: f32 = 3.0;
/// The values marked on the axis of the shares.
const SHARE_MARKS: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

/// The run on screen as far as it is known: the running one, or the one chosen once its log
/// is read.
pub(super) fn live_on_screen(state: &TrainState) -> Option<&LiveRun> {
    match (&state.job, &state.shown) {
        (Some(job), _) => Some(&job.live),
        (None, Some(shown)) => match &shown.view {
            ShownView::Ready(live) => Some(live),
            ShownView::Loading(_) | ShownView::Failed(_) => None,
        },
        (None, None) => None,
    }
}

/// What the change between two shares is called, as they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    More,
    Fewer,
    Same,
}

impl Change {
    fn between(before: f64, now: f64) -> Self {
        let (before, now) = (tenths(before), tenths(now));
        if now > before {
            Self::More
        } else if now < before {
            Self::Fewer
        } else {
            Self::Same
        }
    }

    fn says(self) -> (Sign, &'static str) {
        match self {
            Self::More => (Sign::Done, "dpo.result.more"),
            Self::Fewer => (Sign::Attention, "dpo.result.fewer"),
            Self::Same => (Sign::Hint, "dpo.result.same"),
        }
    }
}

/// Draws how often the model picks the preferred answer, before the training and now.
pub(super) fn before_and_now(ui: &mut Ui, pairs: &PairMeasures, texts: &UiTexts) {
    let title = texts.text("dpo.result.title");
    let hint = texts.text("dpo.result.hint");
    page::section(ui, "dpo.result", &title, Some(&hint), |ui| {
        let (before, now) = match pairs.held_out() {
            HeldOut::Waiting => {
                note(ui, &texts.text("dpo.result.waiting"));
                return;
            }
            HeldOut::Nothing => {
                let button = texts.text("data.hold_out.start");
                let line = texts.format("dpo.result.none_held_out", &[("button", &button)]);
                status_line(ui, Sign::Hint, &line);
                return;
            }
            HeldOut::NotRead => {
                note(ui, &texts.text("dpo.result.not_read"));
                return;
            }
            HeldOut::Measured { before, now } => (before, now),
        };
        two_columns(ui, |ui, first| {
            if first {
                let name = texts.text("dpo.result.before");
                match before {
                    Some(share) => share_ui(ui, &name, share, texts),
                    None => missing_ui(ui, &name, &texts.text("dpo.result.before_not_read")),
                }
            } else {
                match now {
                    Some((step, share)) => {
                        let step = text::count(texts, step);
                        let name = texts.format("dpo.result.now", &[("step", &step)]);
                        share_ui(ui, &name, share, texts);
                    }
                    None => {
                        let name = texts.text("dpo.result.now_open");
                        missing_ui(ui, &name, &texts.text("dpo.result.at_checkpoint"));
                    }
                }
            }
        });
        if let (Some(before), Some((_, now))) = (before, now) {
            let (sign, key) = Change::between(before, now).says();
            status_line(ui, sign, &texts.text(key));
            page::hint(ui, &texts.text("dpo.result.chance"));
        }
    });
}

/// Runs `add` for the first and the second column, beside each other where the room is wide
/// enough, else below each other.
fn two_columns(ui: &mut Ui, mut add: impl FnMut(&mut Ui, bool)) {
    let line = ui.text_style_height(&TextStyle::Body);
    if ui.available_width() < line * COLUMN_LINES * 2.0 {
        ui.push_id("first", |ui| add(ui, true));
        ui.push_id("second", |ui| add(ui, false));
        return;
    }
    let plain = Layout::top_down(Align::Min);
    ui.columns(2, |columns| {
        if let [first, second] = columns {
            first.with_layout(plain, |ui| add(ui, true));
            second.with_layout(plain, |ui| add(ui, false));
        }
    });
}

/// "Before the training: 52%" with a bar as long as the share.
fn share_ui(ui: &mut Ui, name: &str, share: f64, texts: &UiTexts) {
    let line = format!("{name}: {}", percent(share, texts.language()));
    progress_row(ui, &line, Some(share as f32), false);
}

/// A column without a number, and why it has none.
fn missing_ui(ui: &mut Ui, name: &str, why: &str) {
    page::subheading(ui, name);
    note(ui, why);
}

/// Draws how the shares went step by step, behind a fold that is open for experts.
pub(super) fn step_by_step(
    ui: &mut Ui,
    live: &LiveRun,
    pairs: &PairMeasures,
    ctx: &AreaContext<'_>,
) {
    let texts = ctx.texts;
    let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
    let title = texts.text("dpo.steps.title");
    page::fold(ui, "train.dpo.steps", &title, expert, |ui| {
        let words = in_words(pairs, texts).unwrap_or_else(|| summary(live, texts));
        chart(ui, pairs, &words, texts);
        ui.add_space(theme(ui).metrics().gap_s);
        note(ui, &texts.text("dpo.steps.lines"));
        if let Some(moved) = pairs.moved() {
            let share = percent(moved, texts.language());
            note(ui, &texts.format("dpo.steps.moved", &[("share", &share)]));
        }
    });
}

/// The curves of the shares for people who cannot see them: the last value of each.
fn in_words(pairs: &PairMeasures, texts: &UiTexts) -> Option<String> {
    let (step, share) = pairs.of_steps().last()?;
    let step = text::count(texts, step);
    let share = percent(share, texts.language());
    Some(texts.format("dpo.steps.words", &[("step", &step), ("share", &share)]))
}

/// The curves of the shares: a thin line for the pairs of each step, a strong line with a
/// dot at every checkpoint for the pairs held out.
fn chart(ui: &mut Ui, pairs: &PairMeasures, words: &str, texts: &UiTexts) {
    let title = texts.text("dpo.steps.chart");
    a11y::named_scope(ui, A11yRole::Image, &title, Some(words), |ui| {
        let theme = theme(ui);
        let language = texts.language();
        let up = texts.text("dpo.steps.axis");
        let across = texts.text("train.curve.axis_step");
        let titles = AxisTitles {
            across: &across,
            up: &up,
        };
        let size = chart_size(ui, LINES_BELOW);
        let frame = chart_frame(ui, size, titles, &percent(1.0, language));
        let curves = [pairs.of_steps(), pairs.of_held_out()];
        let ends = curves.iter().filter_map(|curve| curve.steps());
        let Some((from, to)) = ends.reduce(|all, one| (all.0.min(one.0), all.1.max(one.1))) else {
            frame.note(&texts.text("dpo.steps.nothing"));
            return;
        };
        for share in SHARE_MARKS {
            let y = frame.plot.bottom() - frame.plot.height() * share as f32;
            frame.value_mark(y, &percent(share, language));
        }
        let place = Place {
            plot: frame.plot,
            from,
            to,
        };
        if to > from {
            for step in round_ticks(from as f64, to as f64, CHART_TICKS, 1.0) {
                frame.across_mark(place.x_of(step), &text::count(texts, step as u64));
            }
        } else {
            frame.across_mark(frame.plot.left(), &text::count(texts, from));
        }
        let metrics = theme.metrics();
        let muted = theme.color(Role::TextMuted);
        let strong = theme.plot_series().first().copied().unwrap_or(muted);
        let thin = Stroke::new(metrics.stroke, muted);
        place.draw(&frame.painter, pairs.of_steps(), thin, None);
        let line = Stroke::new(metrics.strong_stroke, strong);
        let dot = Some(metrics.strong_stroke * 1.5);
        place.draw(&frame.painter, pairs.of_held_out(), line, dot);
    });
}

/// The plot of the shares over the steps `from..=to`.
struct Place {
    plot: Rect,
    from: u64,
    to: u64,
}

impl Place {
    fn x_of(&self, step: f64) -> f32 {
        let span = self.to.saturating_sub(self.from).max(1) as f64;
        let share = ((step - self.from as f64) / span).clamp(0.0, 1.0);
        self.plot.left() + self.plot.width() * share as f32
    }

    fn y_of(&self, share: f64) -> f32 {
        self.plot.bottom() - self.plot.height() * share.clamp(0.0, 1.0) as f32
    }

    /// Draws `curve` as a line with, if asked for, a dot of the radius `dot` at each value.
    fn draw(&self, painter: &Painter, curve: &Curve, stroke: Stroke, dot: Option<f32>) {
        let count = (self.plot.width() / stroke.width.max(1.0)).max(2.0) as usize;
        let mut points = Vec::new();
        for column in curve.columns(self.from, self.to, count) {
            let mark = &column.mark;
            if mark.finite == 0 {
                continue;
            }
            let x = self.x_of(mark.last as f64);
            // Several steps in one column: how far they lie apart is seen as well.
            if mark.high > mark.low {
                let ends = [mark.low, mark.high].map(|share| Pos2::new(x, self.y_of(share)));
                painter.line_segment(ends, stroke);
            }
            points.push(Pos2::new(x, self.y_of(mark.end)));
        }
        if let Some(radius) = dot {
            for point in &points {
                painter.circle_filled(*point, radius, stroke.color);
            }
        }
        painter.add(Shape::line(points, stroke));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_what_the_numbers_shown_say() {
        assert_eq!(Change::between(0.5, 0.75), Change::More);
        assert_eq!(Change::between(0.75, 0.5), Change::Fewer);
        // Both read 50%: no change is claimed that nobody sees.
        assert_eq!(Change::between(0.5, 0.500_01), Change::Same);
    }

    #[test]
    fn a_step_and_a_share_have_their_place_inside_the_plot() {
        let place = Place {
            plot: Rect::from_min_max(Pos2::new(10.0, 0.0), Pos2::new(110.0, 100.0)),
            from: 0,
            to: 4,
        };
        assert_eq!(place.x_of(0.0), 10.0);
        assert_eq!(place.x_of(4.0), 110.0);
        assert_eq!(place.y_of(0.0), 100.0);
        assert_eq!(place.y_of(0.75), 25.0);
    }
}
