//! The axes of a chart: round values, and labels that stay whole.

use easylabs_egui_kit::chart::{AxisTitles, chart_frame, round_range, round_ticks};
use easylabs_egui_kit::testing::{
    drawn_rows, harness_with_settings, harness_with_theme, rows_on_each_other, test_settings,
};
use easylabs_egui_kit::{TextSize, ThemeSettings, theme_of};
use easylabs_theme::{Role, Scale, ThemeKind};
use egui::{Rect, Shape, lerp, vec2};

#[test]
fn ticks_fall_on_round_values_and_never_repeat() {
    assert_eq!(round_ticks(1.0, 4.0, 5, 1.0), [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(
        round_ticks(0.0, 1_000.0, 5, 1.0),
        [0.0, 200.0, 400.0, 600.0, 800.0, 1_000.0]
    );
    assert_eq!(round_ticks(0.74, 4.16, 4, 0.0), [1.0, 2.0, 3.0, 4.0]);
    assert!(round_ticks(2.0, 2.0, 4, 0.0).is_empty());
    assert!(round_ticks(f64::NAN, 1.0, 4, 0.0).is_empty());
}

#[test]
fn a_range_ends_at_round_values_and_moves_only_past_one() {
    let range = round_range(0.47, 2.61, 5);
    assert!(range.0 <= 0.47 && range.1 >= 2.61, "{range:?}");
    for low in [0.46, 0.4, 0.3, 0.2] {
        assert_eq!(round_range(low, 2.61, 5), range, "{low}");
    }
    // 1.8 - 1.6 is a little less than 0.2, and the numbers at both ends still show.
    let (low, high) = round_range(1.43, 1.98, 5);
    let ticks = round_ticks(low, high, 5, 0.0);
    assert_eq!(ticks.len(), 4, "1.4, 1.6, 1.8 and 2.0: {ticks:?}");
    assert_eq!(round_range(1.0, 1.0, 5), (1.0, 1.0));
    assert_eq!(round_range(f64::NAN, 1.0, 5).1, 1.0);
    let (low, _) = round_range(0.001, 0.9, 5);
    assert_eq!(low, 0.0, "an axis that begins at 0 does not go below it");
}

/// Moved outwards, a range can ask for values further apart than before, and for closer ones after
/// that. The numbers stand at its ends all the same.
#[test]
fn a_range_ends_at_the_values_its_own_numbers_have() {
    for (low, high) in [
        (2.3, 2.31),
        (0.0999, 0.1002),
        (3.49, 3.61),
        (99.0, 103.1),
        (97.5, 102.5),
        (467.5554, 467.5646),
        (1_602.543_3, 1_603.460_7),
        (-3.2, 4.1),
    ] {
        for count in 2..=8 {
            let range = round_range(low, high, count);
            assert!(range.0 <= low && range.1 >= high, "{range:?}");
            let ticks = round_ticks(range.0, range.1, count, 0.0);
            let near = |value: f64, end: f64| (value - end).abs() < (range.1 - range.0) / 1_000.0;
            assert!(
                near(ticks[0], range.0) && near(ticks[ticks.len() - 1], range.1),
                "{low} to {high}, about {count}: {ticks:?} in {range:?}"
            );
        }
    }
}

/// A loss that never changes gets a range this narrow when it is smoothed: the mean of equal
/// values is off by their last digit.
#[test]
fn the_ticks_between_two_neighbouring_numbers_come_to_an_end() {
    for loss in [f64::from(std::f32::consts::LN_2), 0.1, 2.5, 1e9] {
        for apart in 1..=8 {
            let high = f64::from_bits(loss.to_bits() + apart);
            let ticks = round_ticks(loss, high, 5, 0.0);
            assert!(
                ticks.len() <= 101,
                "{loss} and {apart} more: {}",
                ticks.len()
            );
            assert!(ticks.iter().all(|tick| tick.is_finite()), "{ticks:?}");
        }
    }
    // Steps of a run that count from a number this high.
    assert!(round_ticks(1e19, 1e19 + 4_096.0, 5, 1.0).len() <= 101);
}

#[test]
fn labels_get_the_digits_their_distance_needs() {
    use easylabs_egui_kit::chart::decimals_for;
    assert_eq!(decimals_for(200.0), 0);
    assert_eq!(decimals_for(1.0), 0);
    assert_eq!(decimals_for(0.5), 1);
    assert_eq!(decimals_for(0.02), 2);
    assert_eq!(decimals_for(f64::NAN), 0);
}

#[test]
fn a_long_number_at_either_end_of_the_axis_stays_whole() {
    const FIRST: &str = "1,000,000";
    const LAST: &str = "2,500,000";
    let harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [420.0, 260.0],
        Rect::NOTHING,
        |ui, field| {
            let titles = AxisTitles {
                across: "Step",
                up: "Loss",
            };
            let frame = chart_frame(ui, vec2(400.0, 200.0), titles, "3");
            frame.across_mark(frame.plot.left(), FIRST);
            frame.across_mark(frame.plot.right(), LAST);
            *field = frame.outer;
        },
    );
    let field = *harness.state();
    for number in [FIRST, LAST] {
        let place = harness
            .output()
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Text(text) if text.galley.text() == number => {
                    Some(Rect::from_min_size(text.pos, text.galley.size()))
                }
                _ => None,
            })
            .expect("the number is drawn");
        assert!(
            field.contains_rect(place),
            "{number} at {place:?} in {field:?}"
        );
    }
}

#[test]
fn the_grid_has_lines_across_and_only_short_marks_along_the_foot() {
    let harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        [420.0, 260.0],
        Rect::NOTHING,
        |ui, plot| {
            let titles = AxisTitles {
                across: "Step",
                up: "Loss",
            };
            let frame = chart_frame(ui, vec2(400.0, 200.0), titles, "3");
            frame.value_mark(frame.plot.center().y, "2");
            frame.across_mark(frame.plot.center().x, "500");
            *plot = frame.plot;
        },
    );
    let plot = *harness.state();
    let quiet = theme_of(&harness.ctx).color(Role::Border);
    let (mut across, mut marks) = (0, 0);
    for clipped in &harness.output().shapes {
        let Shape::LineSegment { points, stroke } = &clipped.shape else {
            continue;
        };
        let [from, to] = *points;
        assert_eq!(stroke.color, quiet, "{from:?} to {to:?}");
        if from.y == to.y {
            assert_eq!((from.x, to.x), (plot.left(), plot.right()));
            across += 1;
        } else {
            assert!(from.y.min(to.y) >= plot.bottom(), "{from:?} to {to:?}");
            marks += 1;
        }
    }
    // The value and the foot of the plot, and the mark of the step.
    assert_eq!((across, marks), (2, 1));
}

/// The last number moves inwards at the edge of the field. In a narrow chart or with large text
/// its neighbour stands there already.
#[test]
fn numbers_along_the_axis_never_lie_on_each_other() {
    const NUMBERS: [&str; 5] = ["2,000", "4,000", "6,000", "8,000", "10,000"];
    for (width, percent) in [(260.0, 100), (456.0, 200)] {
        let settings = ThemeSettings {
            text_size: TextSize::new(percent).unwrap(),
            ..test_settings(ThemeKind::Dark, Scale::default())
        };
        let harness = harness_with_settings(settings, [width + 40.0, 300.0], (), move |ui, ()| {
            let titles = AxisTitles {
                across: "Step",
                up: "Loss",
            };
            let frame = chart_frame(ui, vec2(width, 240.0), titles, "2.50");
            for (share, number) in [0.2_f32, 0.4, 0.6, 0.8, 1.0].into_iter().zip(NUMBERS) {
                frame.across_mark(lerp(frame.plot.x_range(), share), number);
            }
        });
        let rows = drawn_rows(&harness, |_| true);
        let on_each_other = rows_on_each_other(&rows, 0.5);
        assert!(
            on_each_other.is_empty(),
            "{width} wide at {percent} %: {on_each_other:?}"
        );
        let shown: Vec<&str> = rows
            .iter()
            .map(|row| row.text.as_str())
            .filter(|text| NUMBERS.contains(text))
            .collect();
        assert_eq!(shown, NUMBERS[..4], "{width} wide at {percent} %");
    }
}
