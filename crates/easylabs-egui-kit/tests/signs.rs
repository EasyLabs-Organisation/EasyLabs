//! Signs say what they mean by their form, not only by their colour.

use easylabs_egui_kit::{Severity, Sign};
use egui::{Color32, Rect, Stroke, pos2, vec2};

#[test]
fn every_severity_has_a_sign_of_its_own() {
    let all = [Severity::Error, Severity::Warning, Severity::Info];
    for (index, first) in all.iter().enumerate() {
        for second in &all[index + 1..] {
            assert_ne!(first.sign(), second.sign(), "{first:?} and {second:?}");
        }
    }
}

#[test]
fn signs_differ_in_form_when_drawn_in_one_colour() {
    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(16.0, 16.0));
    let stroke = Stroke::new(1.5, Color32::WHITE);
    let forms: Vec<String> = Sign::ALL
        .iter()
        .map(|sign| format!("{:?}", sign.shapes(rect, stroke)))
        .collect();
    for (index, first) in forms.iter().enumerate() {
        for (offset, second) in forms[index + 1..].iter().enumerate() {
            assert_ne!(
                first,
                second,
                "{:?} and {:?}",
                Sign::ALL[index],
                Sign::ALL[index + 1 + offset]
            );
        }
    }
}

#[test]
fn a_sign_stays_inside_its_square() {
    let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(24.0, 24.0));
    for sign in Sign::ALL {
        for shape in sign.shapes(rect, Stroke::new(2.0, Color32::WHITE)) {
            let bounds = shape.visual_bounding_rect();
            assert!(
                rect.expand(2.0).contains_rect(bounds),
                "{sign:?}: {bounds:?}"
            );
        }
    }
}
