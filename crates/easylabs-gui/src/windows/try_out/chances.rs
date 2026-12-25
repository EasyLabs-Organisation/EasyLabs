//! Probabilities as bars, each with its name and its number, so that nothing rests on the
//! length or the colour alone.

use crate::UiTexts;
use easylabs_egui_kit::display::one_line;
use easylabs_egui_kit::number::{Digits, format_number};
use easylabs_egui_kit::{theme, track_fill};
use easylabs_theme::Role;
use easylabs_workbench::TryOutChance;
use egui::{
    Rect, RichText, Sense, Stroke, StrokeKind, TextStyle, TextWrapMode, Ui, WidgetInfo, WidgetText,
    accesskit, pos2, vec2,
};

/// The share of the room the names take at most; the bars and the numbers get the rest.
const NAME_SHARE: f32 = 0.4;
/// Below this percentage the number would read as 0.
const SMALLEST_PERCENT: f64 = 0.05;

/// A probability in percent, never "0" while it is above 0.
pub(super) fn percent(texts: &UiTexts, probability: f64) -> String {
    let number = |value: f64| format_number(value, Digits::Decimals(1), texts.language());
    let percent = probability * 100.0;
    if percent > 0.0 && percent < SMALLEST_PERCENT {
        return texts.format("try_out.percent_below", &[("number", &number(0.1))]);
    }
    texts.format("try_out.percent", &[("number", &number(percent))])
}

/// Draws `chances` as rows of name, bar and number, in their order. The one with the id
/// `chosen` says so in its name; it gets a row of its own if it is not among them.
pub(super) fn chance_rows(
    ui: &mut Ui,
    texts: &UiTexts,
    chances: &[TryOutChance],
    chosen: Option<&TryOutChance>,
) {
    let extra = chosen.filter(|chosen| chances.iter().all(|chance| chance.id != chosen.id));
    let rows: Vec<Row> = chances
        .iter()
        .chain(extra)
        .map(|chance| {
            let name = one_line(chance.name.get(texts.language())).into_owned();
            let is_chosen = chosen.is_some_and(|chosen| chosen.id == chance.id);
            Row {
                name: if is_chosen {
                    texts.format("try_out.chosen", &[("name", &name)])
                } else {
                    name
                },
                number: percent(texts, chance.probability),
                share: chance.probability.clamp(0.0, 1.0) as f32,
                strong: is_chosen,
            }
        })
        .collect();
    let widest = |text: fn(&Row) -> &str| {
        rows.iter()
            .map(|row| {
                WidgetText::from(text(row))
                    .into_galley(
                        ui,
                        Some(TextWrapMode::Extend),
                        f32::INFINITY,
                        TextStyle::Body,
                    )
                    .size()
                    .x
            })
            .fold(0.0, f32::max)
            // A little more, so that rounding never cuts the widest text.
            + 1.0
    };
    let names = widest(|row| &row.name).min(ui.available_width() * NAME_SHARE);
    let numbers = widest(|row| &row.number);
    for row in &rows {
        draw(ui, row, names, numbers);
    }
}

/// One probability, ready to be drawn.
struct Row {
    name: String,
    number: String,
    share: f32,
    strong: bool,
}

/// Draws one row: the name in a column `names` wide, the bar, and the number at the end in
/// a column `numbers` wide.
fn draw(ui: &mut Ui, row: &Row, names: f32, numbers: f32) {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let height = ui
        .text_style_height(&TextStyle::Body)
        .max(metrics.progress_height);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let label = format!("{}: {}", row.name, row.number);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(
            accesskit::Role::ProgressIndicator,
            ui.is_enabled(),
            label.as_str(),
        );
        // The value of a progress indicator is a percentage.
        info.value = Some((f64::from(row.share) * 100.0).round());
        info
    });
    if ui.is_rect_visible(rect) {
        let color = kit.color(Role::Text);
        let write = |text: RichText, width: f32| {
            WidgetText::from(text).into_galley(
                ui,
                Some(TextWrapMode::Truncate),
                width,
                TextStyle::Body,
            )
        };
        let name = RichText::new(row.name.as_str());
        let name = write(if row.strong { name.strong() } else { name }, names);
        let number = write(RichText::new(row.number.as_str()), f32::INFINITY);
        let middle = |height: f32| rect.center().y - height / 2.0;
        let painter = ui.painter();
        let name_at = pos2(rect.left(), middle(name.size().y));
        painter.galley(name_at, name, color);
        let number_at = pos2(rect.right() - number.size().x, middle(number.size().y));
        painter.galley(number_at, number, color);
        let bar = Rect::from_min_max(
            pos2(
                rect.left() + names + metrics.gap_s,
                middle(metrics.progress_height),
            ),
            pos2(
                rect.right() - numbers - metrics.gap_s,
                middle(metrics.progress_height) + metrics.progress_height,
            ),
        );
        if bar.is_positive() {
            // Like every bar of the window: a quiet fill for the whole, in high contrast an edge.
            let corner = kit.corner(metrics.radius_s);
            let ground = if kit.outlines() {
                Role::InsetBg
            } else {
                Role::HoverBg
            };
            painter.rect_filled(bar, corner, kit.color(ground));
            track_fill(painter, bar, corner, row.share, kit.color(Role::Accent));
            if kit.outlines() {
                painter.rect_stroke(
                    bar,
                    corner,
                    Stroke::new(metrics.hairline, kit.color(Role::BorderStrong)),
                    StrokeKind::Inside,
                );
            }
        }
    }
    response.on_hover_text(label);
}

#[cfg(test)]
mod tests {
    use super::percent;
    use crate::UiTexts;
    use easylabs_i18n::Language;

    #[test]
    fn a_probability_is_written_in_the_form_of_the_language_and_never_as_a_false_zero() {
        let english = UiTexts::new(Language::En).unwrap();
        let german = UiTexts::new(Language::De).unwrap();
        assert_eq!(percent(&english, 0.712), "71.2 %");
        assert_eq!(percent(&german, 0.712), "71,2 %");
        assert_eq!(percent(&german, 1.0), "100,0 %");
        assert_eq!(percent(&german, 0.000_01), "unter 0,1 %");
        assert_eq!(percent(&english, 0.0), "0.0 %");
    }
}
