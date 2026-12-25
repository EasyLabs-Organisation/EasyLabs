//! The pane with the curves: the losses of the chosen runs on top of each other.
//!
//! The curves of a variant have one colour, and no two curves the same line pattern and marks
//! ([`SeriesLook`](super::style::SeriesLook)); the legend names both in words.
//!
//! A value that is not finite is never joined to its neighbours: the line stops and
//! a hollow, crossed box marks the step at the upper edge (NaN, +infinity) or the lower edge
//! (-infinity). On a logarithmic axis a value of 0 or less cannot be placed; the line stops
//! there as well and the legend says how many. Smoothing is marked inside the plot and
//! above it. A plot has no node for assistive technology, so the same is said in words, as
//! the description of the plot and in a list that can be opened.

use super::analysis::{Prepared, RunFigures};
use super::curve::{CurveProblem, DisplayCurve};
use super::numbers::{NonFinite, number, whole};
use super::report_view::{called, variant_names, variant_title};
use super::style::{SeriesStyle, hollow_mark, line, mark, sample};
use super::text::outside;
use super::{SmoothKind, ViewSettings};
use crate::areas::loss_axis;
use crate::names::ListedRuns;
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::chart::{AxisTitles, chart_frame, chart_size, round_ticks, view_start};
use easylabs_egui_kit::theme::proportions::CHART_TICKS;
use easylabs_egui_kit::{Sign, a11y, page, status_line, theme};
use easylabs_workbench::{Arrangement, RunId};
use egui::accesskit::Role as A11yRole;
use egui::{DragValue, Label, Pos2, Rect, ScrollArea, Sense, TextStyle, Ui, vec2};
use std::collections::BTreeMap;

/// The sizes of the lines and marks of the curves, from the theme in force.
struct Sizes {
    /// The width of the lines.
    line: f32,
    /// The size of the marks on the lines.
    mark: f32,
}

impl Sizes {
    fn of(ui: &Ui) -> Self {
        let metrics = *theme(ui).metrics();
        Self {
            line: metrics.strong_stroke,
            mark: metrics.gap_s,
        }
    }
}

/// For how many runs at most the chart leaves the legend room below it; more of them scroll.
const LEGEND_RUNS: usize = 8;

/// About how many marks each piece of a curve gets.
const MARKS_PER_PIECE: usize = 6;

/// The short status of the pane: whether the curves are smoothed, and how.
pub fn status(view: &ViewSettings, texts: &UiTexts) -> String {
    match smoothing_words(view, texts) {
        Some(words) => texts.format("compare.curves.status_smoothed", &[("how", &words)]),
        None => String::new(),
    }
}

/// How the curves are smoothed, in words; `None` if they are not.
fn smoothing_words(view: &ViewSettings, texts: &UiTexts) -> Option<String> {
    let width = view.smooth_width.max(1).to_string();
    match view.smooth {
        SmoothKind::None => None,
        SmoothKind::Moving => Some(texts.format(
            "compare.curves.smoothed_moving",
            &[("width", width.as_str())],
        )),
        SmoothKind::Exponential => Some(texts.format(
            "compare.curves.smoothed_exponential",
            &[("width", width.as_str())],
        )),
    }
}

/// Draws the pane, with the runs called as `names` has them.
pub fn ui(
    ui: &mut Ui,
    ctx: &mut AreaContext<'_>,
    names: &ListedRuns,
    prepared: &Prepared,
    view: &mut ViewSettings,
    stale: bool,
) {
    let texts = ctx.texts;
    ScrollArea::vertical()
        .id_salt("compare.curves")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            view_start(ui);
            if stale {
                status_line(ui, Sign::Hint, &texts.text("compare.updating"));
            }
            if let Some(words) = smoothing_words(view, texts) {
                let banner = texts.format("compare.curves.smoothed_banner", &[("how", &words)]);
                status_line(ui, Sign::Attention, &banner);
            }
            let summary = summary_lines(prepared, names, ctx);
            let name = texts.text("compare.curves.plot_name");
            let description = summary.join(" ");
            let mut hidden = Vec::new();
            a11y::named_scope(ui, A11yRole::Image, &name, Some(&description), |ui| {
                hidden = plot(ui, ctx, prepared, view);
            });
            ui.add_space(theme(ui).metrics().gap_s);
            legend(ui, ctx, names, prepared, &hidden);
            ui.add_space(theme(ui).metrics().gap_s);
            // Below the curves, so that they have the same room whether it is open or not.
            controls(ui, ctx, view);
            if ctx.settings.workspace.explanations {
                ui.add_space(theme(ui).metrics().gap_s);
                page::hint(ui, &texts.text("compare.curves.explain"));
            }
            page::fold_header(ui, texts.text("compare.curves.in_words"))
                .id_salt("compare.curves.in_words")
                .show(ui, |ui| {
                    for line in &summary {
                        ui.add(Label::new(line.as_str()).wrap());
                    }
                });
        });
}

/// The controls of the plot, behind a fold that is open in the expert view: the scale of the
/// loss axis and the smoothing.
fn controls(ui: &mut Ui, ctx: &AreaContext<'_>, view: &mut ViewSettings) {
    let texts = ctx.texts;
    let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
    page::fold(
        ui,
        "compare.curves.advanced",
        &texts.text("compare.curves.advanced"),
        expert,
        |ui| {
            page::button_row(ui, |ui| {
                ui.label(texts.text("compare.curves.axis"));
                ui.selectable_value(
                    &mut view.log_scale,
                    false,
                    texts.text("compare.curves.scale_linear"),
                );
                ui.selectable_value(
                    &mut view.log_scale,
                    true,
                    texts.text("compare.curves.scale_log"),
                );
            });
            page::button_row(ui, |ui| {
                ui.label(texts.text("compare.curves.smoothing"));
                for (kind, key) in [
                    (SmoothKind::None, "compare.curves.smoothing_none"),
                    (SmoothKind::Moving, "compare.curves.smoothing_moving"),
                    (
                        SmoothKind::Exponential,
                        "compare.curves.smoothing_exponential",
                    ),
                ] {
                    ui.selectable_value(&mut view.smooth, kind, texts.text(key));
                }
                if view.smooth != SmoothKind::None {
                    let label = texts.text("compare.curves.smoothing_width");
                    ui.label(&label);
                    let field = ui.add(DragValue::new(&mut view.smooth_width).range(2..=1_000));
                    a11y::name(ui.ctx(), field.id, &label, None);
                }
            });
            if ctx.settings.workspace.explanations {
                page::hint(ui, &texts.text("compare.curves.smoothing_explain"));
            }
            page::hint(ui, &texts.text("compare.curves.no_time_axis"));
        },
    );
}

/// The axes of the plot: steps across, the loss up.
struct Axes {
    rect: Rect,
    steps: (f64, f64),
    /// The loss range, as log10 of the loss on a logarithmic axis.
    values: (f64, f64),
    log: bool,
}

impl Axes {
    /// Where the loss `value` at `step` lies; `None` where it cannot be placed.
    fn place(&self, step: u64, value: f64) -> Option<Pos2> {
        let y = self.y_of(value)?;
        Some(Pos2::new(self.x_of(step), y))
    }

    fn x_of(&self, step: u64) -> f32 {
        let (low, high) = self.steps;
        let share = (step as f64 - low) / (high - low);
        self.rect.left() + (share as f32) * self.rect.width()
    }

    fn y_of(&self, value: f64) -> Option<f32> {
        let value = if self.log {
            if value <= 0.0 || !value.is_finite() {
                return None;
            }
            value.log10()
        } else {
            value
        };
        let (low, high) = self.values;
        let share = (value - low) / (high - low);
        Some(self.rect.bottom() - (share as f32) * self.rect.height())
    }
}

/// The numbers at the axis of the loss, from its foot upwards.
fn loss_ticks(axes: &Axes, texts: &UiTexts) -> Vec<(f64, String)> {
    let (low, high) = axes.values;
    if axes.log {
        loss_axis::ticks(10_f64.powf(low), 10_f64.powf(high), true, texts)
    } else {
        loss_axis::ticks(low, high, false, texts)
    }
}

/// What the axis spans for losses from `low` to `high`, both as log10 on a logarithmic axis
/// (`log`): a little more than those there, else the round values around them. A single value
/// gets a range around it.
fn spanned(low: f64, high: f64, log: bool) -> (f64, f64) {
    if high <= low {
        let pad = if low == 0.0 { 1.0 } else { low.abs() * 0.1 };
        (low - pad, high + pad)
    } else if log {
        let pad = (high - low) * 0.05;
        (low - pad, high + pad)
    } else {
        loss_axis::span(low, high, false)
    }
}

/// The axes for the curves of `prepared`; `None` if there is no value to place.
fn axes(prepared: &Prepared, log: bool, rect: Rect) -> Option<Axes> {
    let mut steps = (u64::MAX, 0_u64);
    let mut values = (f64::INFINITY, f64::NEG_INFINITY);
    for curve in prepared.curves.values().flatten() {
        for point in curve.pieces.iter().flatten() {
            steps = (steps.0.min(point.step), steps.1.max(point.step));
            if log && point.value <= 0.0 {
                continue;
            }
            let value = if log {
                point.value.log10()
            } else {
                point.value
            };
            values = (values.0.min(value), values.1.max(value));
        }
        for point in &curve.marks {
            steps = (steps.0.min(point.step), steps.1.max(point.step));
        }
    }
    if steps.0 > steps.1 || !values.0.is_finite() || !values.1.is_finite() {
        return None;
    }
    let steps = if steps.0 == steps.1 {
        (steps.0 as f64 - 1.0, steps.1 as f64 + 1.0)
    } else {
        (steps.0 as f64, steps.1 as f64)
    };
    Some(Axes {
        rect,
        steps,
        values: spanned(values.0, values.1, log),
        log,
    })
}

/// Draws the plot with its axes: the loss up, the steps across, round values on both, a
/// title on each axis. Returns for each run how many of its values a logarithmic axis
/// cannot place (0 or less), in the order of the runs.
fn plot(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    prepared: &Prepared,
    view: &ViewSettings,
) -> Vec<usize> {
    let texts = ctx.texts;
    let language = texts.language();
    let kit = theme(ui);
    let colors = kit.plot_series().to_vec();
    let mut hidden = vec![0; prepared.order.len()];
    let found = axes(prepared, view.log_scale, Rect::NOTHING);
    let ticks = found
        .as_ref()
        .map(|axes| loss_ticks(axes, texts))
        .unwrap_or_default();
    let widest = ticks
        .iter()
        .map(|(_, label)| label.as_str())
        .max_by_key(|label| label.chars().count())
        .unwrap_or_default();
    let up = texts.text(if view.log_scale {
        "compare.curves.y_log"
    } else {
        "compare.curves.y_linear"
    });
    let across = texts.text("compare.curves.axis_steps");
    let size = chart_size(ui, legend_lines(ui, prepared.order.len()));
    let frame = chart_frame(
        ui,
        size,
        AxisTitles {
            across: &across,
            up: &up,
        },
        widest,
    );
    let Some(mut axes) = found else {
        frame.note(&texts.text("compare.curves.nothing_to_draw"));
        return hidden;
    };
    axes.rect = frame.plot;
    for (value, label) in &ticks {
        if let Some(y) = axes.y_of(*value) {
            frame.value_mark(y, label);
        }
    }
    let (low, high) = axes.steps;
    for step in round_ticks(low.max(0.0), high, CHART_TICKS, 1.0) {
        frame.across_mark(axes.x_of(step as u64), &whole(step as u64, language));
    }
    if view.smooth != SmoothKind::None {
        // The tag says in a form, not only in a colour, that the lines are not the raw
        // values: the sign of the kit stands before it.
        frame.tag(
            ui,
            Sign::Attention,
            &texts.text("compare.curves.smoothed_tag"),
        );
    }
    let sizes = Sizes::of(ui);
    let clipped = frame.painter.with_clip_rect(axes.rect.expand(sizes.mark));
    for (index, run) in prepared.order.iter().enumerate() {
        let Some(Ok(curve)) = prepared.curves.get(run) else {
            continue;
        };
        let Some(look) = prepared.looks.get(run) else {
            continue;
        };
        hidden[index] = draw_curve(&clipped, &axes, curve, &look.style(&colors), &sizes);
    }
    hidden
}

/// Draws one curve; returns how many of its values could not be placed.
fn draw_curve(
    painter: &egui::Painter,
    axes: &Axes,
    curve: &DisplayCurve,
    style: &SeriesStyle,
    sizes: &Sizes,
) -> usize {
    let mut hidden = 0;
    for piece in &curve.pieces {
        let mut stretch: Vec<Pos2> = Vec::new();
        let mut stretches: Vec<Vec<Pos2>> = Vec::new();
        for point in piece {
            match axes.place(point.step, point.value) {
                Some(position) => stretch.push(position),
                None => {
                    hidden += 1;
                    if !stretch.is_empty() {
                        stretches.push(std::mem::take(&mut stretch));
                    }
                }
            }
        }
        if !stretch.is_empty() {
            stretches.push(stretch);
        }
        for stretch in &stretches {
            line(painter, stretch, style, sizes.line);
            let every = (stretch.len() / MARKS_PER_PIECE).max(1);
            for (at, position) in stretch.iter().enumerate() {
                if at % every == 0 || at + 1 == stretch.len() {
                    mark(painter, *position, style, sizes.mark);
                }
            }
        }
    }
    for point in &curve.marks {
        let x = axes.x_of(point.step);
        let y = if point.value == f64::NEG_INFINITY {
            axes.rect.bottom() - sizes.mark
        } else {
            axes.rect.top() + sizes.mark
        };
        hollow_mark(painter, Pos2::new(x, y), style, sizes.mark + sizes.line);
    }
    hidden
}

/// How many lines of body text the legend of `runs` runs takes with the gaps around its
/// entries, each of one line: it stays in view with the chart where the pane is tall enough.
fn legend_lines(ui: &Ui, runs: usize) -> f32 {
    let line = ui.text_style_height(&TextStyle::Body);
    let gap = ui.spacing().item_spacing.y;
    let entries = runs.min(LEGEND_RUNS) as f32 * (line + gap);
    (gap + entries + theme(ui).metrics().gap_xs) / line
}

/// The places of the chosen runs in the order of the legend: one variant after the other, and
/// within it by seed. Runs that could not be loaded come last.
fn legend_order(prepared: &Prepared) -> Vec<usize> {
    let mut places: Vec<usize> = (0..prepared.order.len()).collect();
    places.sort_by_key(|place| {
        let run = &prepared.order[*place];
        let mut groups = prepared.groups.iter();
        let variant = groups.position(|group| group.runs.contains(run));
        let seed = prepared.figures.get(run).map(|figures| figures.seed);
        (variant.unwrap_or(usize::MAX), seed)
    });
    places
}

/// What the legend says of `run`, which is called `name` everywhere else: its variant, where
/// several are compared, and its seed. The name stands with them where two runs of a variant
/// have the same seed, and alone where there is nothing to tell the run from, or nothing is
/// known of it.
fn legend_words(
    prepared: &Prepared,
    run: &RunId,
    name: &str,
    variants: &BTreeMap<String, String>,
    texts: &UiTexts,
) -> Vec<String> {
    let seed = prepared.figures.get(run).map(|figures| figures.seed);
    let known = prepared.group_of(run).zip(seed);
    let Some((group, seed)) = known.filter(|_| prepared.order.len() > 1) else {
        return vec![name.to_owned()];
    };
    let mut words = Vec::new();
    if prepared.groups.len() > 1 {
        words.push(variant_title(&group.label, variants, texts));
    }
    words.push(texts.format("compare.curves.legend_seed", &[("seed", &seed.to_string())]));
    if group.seeds.iter().filter(|other| **other == seed).count() > 1 {
        words.push(name.to_owned());
    }
    words
}

/// The legend: for each run its sample, its variant and its seed ([`legend_words`]), and what is
/// special about its curve. The name of the run, and of its files, shows over the entry. A
/// screen reader hears the name as well, and the line pattern and the marks in words.
fn legend(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    names: &ListedRuns,
    prepared: &Prepared,
    hidden: &[usize],
) {
    let texts = ctx.texts;
    let colors = theme(ui).plot_series().to_vec();
    let line = ui.text_style_height(&TextStyle::Body);
    let called = called(&prepared.order, names, texts);
    let variants = variant_names(prepared, names, ctx);
    for index in legend_order(prepared) {
        let (run, name) = (&prepared.order[index], &called[index]);
        let style = prepared.looks.get(run).map(|look| look.style(&colors));
        let mut notes = Vec::new();
        match prepared.curves.get(run) {
            None => notes.push(texts.text("compare.curves.not_loaded")),
            Some(Err(error)) => {
                notes.push(texts.format("compare.curves.not_drawable", &[("code", error.code())]))
            }
            Some(Ok(curve)) => {
                if curve.non_finite > 0 {
                    notes.push(texts.format(
                        "compare.curves.not_finite_note",
                        &[("count", &curve.non_finite.to_string())],
                    ));
                }
                if curve.thinned {
                    notes.push(texts.text("compare.curves.thinned_note"));
                }
            }
        }
        if let Some(count) = hidden.get(index).copied().filter(|count| *count > 0) {
            notes.push(texts.format(
                "compare.curves.log_hidden_note",
                &[("count", &count.to_string())],
            ));
        }
        if let Some(problem) = prepared
            .figures
            .get(run)
            .and_then(|figures| figures.problem)
        {
            notes.push(problem_text(problem, ctx));
        }
        let mut words = legend_words(prepared, run, name, &variants, texts);
        let shown = words.join(" · ");
        let mut over = Vec::new();
        if !words.contains(name) {
            over.push(name.clone());
            words.push(name.clone());
        }
        let technical = outside(run.as_str());
        if *name != technical {
            over.push(technical);
        }
        if let Some(style) = &style {
            words.push(format!(
                "{}, {}",
                texts.text(style.dash.key()),
                texts.text(style.mark.key())
            ));
        }
        ui.scope(|ui| {
            // As high as a line of text, not as a control: nothing here is clicked.
            ui.spacing_mut().interact_size.y = line;
            ui.horizontal_wrapped(|ui| {
                let sample_size = vec2(
                    theme(ui).metrics().min_interactive,
                    ui.text_style_height(&TextStyle::Small),
                );
                let (rect, _) = ui.allocate_exact_size(sample_size, Sense::hover());
                if let Some(style) = &style {
                    let width = theme(ui).metrics().strong_stroke;
                    sample(ui.painter(), rect, style, width);
                }
                let mut label = ui.add(Label::new(shown).wrap());
                if !over.is_empty() {
                    label = label.on_hover_text(over.join("\n"));
                }
                a11y::whole_text(ui.ctx(), label.id, &words.join(" · "));
            });
        });
        for note in notes {
            status_line(ui, Sign::Attention, &note);
        }
    }
}

/// Why a curve ends early, in words.
pub fn problem_text(problem: CurveProblem, ctx: &AreaContext<'_>) -> String {
    let language = ctx.texts.language();
    match problem {
        CurveProblem::StepsBackwards {
            event,
            previous,
            found,
        } => ctx.texts.format(
            "compare.curves.steps_backwards",
            &[
                ("event", &whole(event as u64, language)),
                ("previous", &whole(previous, language)),
                ("found", &whole(found, language)),
            ],
        ),
        CurveProblem::TooLong { kept } => ctx.texts.format(
            "compare.curves.too_long",
            &[("count", &whole(kept as u64, language))],
        ),
    }
}

/// A loss in words: its number, or what it is if it is not one.
fn value_words(value: f64, ctx: &AreaContext<'_>) -> String {
    number(value, ctx.texts.language()).unwrap_or_else(|| {
        NonFinite::of(value)
            .map(|kind| ctx.texts.text(kind.key()))
            .unwrap_or_default()
    })
}

/// Each curve in one sentence, for screen readers and for the list in words.
fn summary_lines(prepared: &Prepared, names: &ListedRuns, ctx: &AreaContext<'_>) -> Vec<String> {
    let texts = ctx.texts;
    let language = texts.language();
    prepared
        .order
        .iter()
        .zip(called(&prepared.order, names, texts))
        .map(|(run, name)| {
            let Some(figures) = prepared.figures.get(run) else {
                return texts.format("compare.curves.summary_not_loaded", &[("run", &name)]);
            };
            sentence(&name, figures, ctx, language)
        })
        .collect()
}

fn sentence(
    name: &str,
    figures: &RunFigures,
    ctx: &AreaContext<'_>,
    language: easylabs_i18n::Language,
) -> String {
    let texts = ctx.texts;
    let (Some(first), Some(last)) = (figures.first, figures.last) else {
        return texts.format("compare.curves.summary_empty", &[("run", name)]);
    };
    let best = figures
        .best
        .map(|best| {
            texts.format(
                "compare.curves.summary_best",
                &[
                    ("value", &value_words(best.value, ctx)),
                    ("step", &whole(best.step, language)),
                ],
            )
        })
        .unwrap_or_else(|| texts.text("compare.curves.summary_no_best"));
    let mut sentence = texts.format(
        "compare.curves.summary",
        &[
            ("run", name),
            ("steps", &whole(last.step, language)),
            ("first", &value_words(first.value, ctx)),
            ("last", &value_words(last.value, ctx)),
            ("best", &best),
        ],
    );
    if figures.not_finite > 0 {
        sentence.push(' ');
        sentence.push_str(&texts.format(
            "compare.curves.not_finite_note",
            &[("count", &figures.not_finite.to_string())],
        ));
    }
    sentence
}
