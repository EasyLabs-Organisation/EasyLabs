//! The window "About EasyLabs" at the sizes of the program's window from the smallest
//! (480 × 360) upwards, in English and in German, with text at 100 % and 200 % and the
//! interface at 100 % and 200 %: the window lies on the screen, every button and field is
//! inside it, at once or once scrolled to as a screen reader does, and every field and
//! button has a name.

mod about_support;
mod common;
mod library_support;

use about_support::{Lab, Store, licence_file, open_about, packages, start};
use easylabs_gui::App;
use easylabs_i18n::Language;
use egui::accesskit::Role;
use egui::{Key, Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{all_labels, calm, wait_for};

/// What may stick out because of rounding.
const SLACK: f32 = 0.5;

const SIZES: [Vec2; 6] = [
    vec2(480.0, 360.0),
    vec2(480.0, 768.0),
    vec2(600.0, 440.0),
    vec2(800.0, 600.0),
    vec2(1280.0, 360.0),
    vec2(1280.0, 800.0),
];

struct Words {
    language: Language,
    title: &'static str,
    open: &'static str,
    others: &'static str,
    close: &'static str,
    /// The title of the folded licence of EasyLabs.
    licence: &'static str,
}

const ENGLISH: Words = Words {
    language: Language::En,
    title: "About EasyLabs",
    open: "about easylabs",
    others: "Third-party licenses",
    close: "Close",
    licence: "EasyLabs is under the MIT License.",
};

const GERMAN: Words = Words {
    language: Language::De,
    title: "Über EasyLabs",
    open: "über easylabs",
    others: "Fremde Lizenzen",
    close: "Schließen",
    licence: "EasyLabs steht unter der MIT-Lizenz.",
};

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.min.x >= outer.min.x - SLACK
        && inner.min.y >= outer.min.y - SLACK
        && inner.max.x <= outer.max.x + SLACK
        && inner.max.y <= outer.max.y + SLACK
}

fn window(harness: &Harness<'static, App>, title: &str) -> Option<Rect> {
    harness
        .query_all_by_label(title)
        .find(|node| node.accesskit_node().role() == Role::Window)
        .map(|node| node.rect())
}

/// The buttons and fields inside the window: their names and places.
fn controls(harness: &Harness<'static, App>, title: &str) -> Vec<(String, Rect)> {
    let Some(group) = harness
        .query_all_by_label(title)
        .find(|node| node.accesskit_node().role() == Role::Group)
    else {
        return Vec::new();
    };
    group
        .children_recursive()
        .filter(|node| {
            matches!(
                node.accesskit_node().role(),
                Role::Button | Role::Link | Role::TextInput | Role::DisclosureTriangle
            )
        })
        .map(|node| {
            let label = node.accesskit_node().label().unwrap_or_default();
            (label, node.rect())
        })
        .collect()
}

/// What is wrong with the page shown.
fn problems(lab: &mut Lab, words: &Words, case: &str) -> Vec<String> {
    calm(&mut lab.harness);
    let screen = lab.harness.ctx.content_rect();
    let mut found = Vec::new();
    let Some(frame) = window(&lab.harness, words.title) else {
        return vec![format!("{case}: no window: {:?}", all_labels(&lab.harness))];
    };
    if !inside(frame, screen) {
        found.push(format!("{case}: the window {frame:?} leaves {screen:?}"));
    }
    for (label, rect) in controls(&lab.harness, words.title) {
        if label.trim().is_empty() {
            found.push(format!("{case}: a control without a name at {rect:?}"));
        }
        // Nothing is off to the side: the window scrolls up and down only.
        if rect.min.x < frame.min.x - SLACK || rect.max.x > frame.max.x + SLACK {
            found.push(format!("{case}: “{label}” at {rect:?} beside {frame:?}"));
        }
        if inside(rect, frame) {
            continue;
        }
        let node = lab
            .harness
            .query_all_by_label(&label)
            .find(|node| node.rect() == rect);
        let Some(node) = node else {
            continue;
        };
        node.scroll_to_me();
        calm(&mut lab.harness);
        let now: Vec<Rect> = controls(&lab.harness, words.title)
            .into_iter()
            .filter(|(other, _)| *other == label)
            .map(|(_, rect)| rect)
            .collect();
        // A control higher than the window itself cannot be inside it as a whole.
        if !now
            .iter()
            .any(|rect| inside(*rect, frame) || rect.height() > frame.height())
        {
            found.push(format!(
                "{case}: “{label}” cannot be scrolled into {frame:?}: {now:?}"
            ));
        }
    }
    found
}

/// The button labelled `label`.
fn button_named<'a>(lab: &'a Lab, label: &'a str) -> egui_kittest::Node<'a> {
    lab.harness
        .query_all_by_label(label)
        .find(|node| node.accesskit_node().role() == Role::Button)
        .unwrap_or_else(|| panic!("no button “{label}”: {:?}", all_labels(&lab.harness)))
}

fn click_named(lab: &mut Lab, label: &str) {
    // Into view first, as a person would: the page may be scrolled.
    button_named(lab, label).scroll_to_me();
    calm(&mut lab.harness);
    button_named(lab, label).click();
    calm(&mut lab.harness);
}

/// Opens or closes the fold titled `title`, also where it is scrolled out of view.
fn click_fold(lab: &mut Lab, title: &str) {
    lab.harness
        .get_by_role_and_label(Role::DisclosureTriangle, title)
        .click_accesskit();
    calm(&mut lab.harness);
}

/// Every page at every size, with the licence file (`with_file`) or without it.
fn every_page(words: &Words, text: u16, scale: u16, with_file: bool) -> Vec<String> {
    let mut found = Vec::new();
    let store = if with_file {
        Store::file(&licence_file(&packages()))
    } else {
        Store::missing()
    };
    let name = format!(
        "about-sizes-{:?}-{text}-{scale}-{with_file}",
        words.language
    );
    let mut lab = start(&name, vec2(1280.0, 800.0), store, |settings| {
        settings.language = Some(words.language);
        settings.appearance.text_size_percent = text;
        settings.appearance.scale_percent = scale;
    });
    for size in SIZES {
        lab.harness.set_size(size);
        calm(&mut lab.harness);
        let case = format!(
            "{:?}, text {text} %, scale {scale} %, file {with_file}, {size:?}",
            words.language
        );
        open_about(&mut lab.harness, words.open);
        found.extend(problems(&mut lab, words, &format!("{case}, overview")));
        // The licence unfolded as well, and folded again for the next size.
        click_fold(&mut lab, words.licence);
        found.extend(problems(&mut lab, words, &format!("{case}, licence")));
        click_fold(&mut lab, words.licence);
        click_named(&mut lab, words.others);
        wait_for(&mut lab.harness, "read", |harness| {
            !harness.state().is_busy()
        });
        found.extend(problems(&mut lab, words, &format!("{case}, list")));
        // The first entry: from the search field one step down, then Enter.
        lab.harness.key_press(Key::ArrowDown);
        calm(&mut lab.harness);
        lab.harness.key_press(Key::Enter);
        calm(&mut lab.harness);
        found.extend(problems(&mut lab, words, &format!("{case}, entry")));
        // The buttons of the pages stay in reach: by keyboard, Escape twice closes.
        lab.harness.key_press(Key::Escape);
        calm(&mut lab.harness);
        lab.harness.key_press(Key::Escape);
        calm(&mut lab.harness);
        if window(&lab.harness, words.title).is_some() {
            found.push(format!("{case}: the window did not close"));
        }
    }
    found
}

#[track_caller]
fn assert_none(found: Vec<String>) {
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn every_control_is_in_reach_in_english() {
    assert_none(every_page(&ENGLISH, 100, 100, true));
}

#[test]
fn every_control_is_in_reach_in_german() {
    assert_none(every_page(&GERMAN, 100, 100, true));
}

#[test]
fn every_control_is_in_reach_with_large_text() {
    assert_none(every_page(&ENGLISH, 200, 100, true));
    assert_none(every_page(&GERMAN, 200, 100, false));
}

#[test]
fn every_control_is_in_reach_with_a_large_interface() {
    assert_none(every_page(&GERMAN, 100, 200, true));
    assert_none(every_page(&ENGLISH, 200, 200, false));
}

/// The button "Close" is in view without any scrolling wherever the screen has room for it.
#[test]
fn close_is_in_view_at_the_smallest_window() {
    for (words, text) in [
        (&ENGLISH, 100),
        (&GERMAN, 100),
        (&ENGLISH, 200),
        (&GERMAN, 200),
    ] {
        let name = format!("about-close-{:?}-{text}", words.language);
        let mut lab = start(&name, vec2(480.0, 360.0), Store::missing(), |settings| {
            settings.language = Some(words.language);
            settings.appearance.text_size_percent = text;
        });
        open_about(&mut lab.harness, words.open);
        let screen = lab.harness.ctx.content_rect();
        let close = lab.harness.get_by_label(words.close).rect();
        assert!(
            inside(close, screen),
            "{:?} {text}: {close:?} in {screen:?}",
            words.language
        );
    }
}

/// The head is as wide as the window: the title stands at its left and the cross at its
/// right, in one row.
#[test]
fn the_head_spans_the_window() {
    for (words, text) in [
        (&ENGLISH, 100),
        (&GERMAN, 100),
        (&ENGLISH, 200),
        (&GERMAN, 200),
    ] {
        let name = format!("about-head-{:?}-{text}", words.language);
        let mut lab = start(&name, vec2(1280.0, 800.0), Store::missing(), |settings| {
            settings.language = Some(words.language);
            settings.appearance.text_size_percent = text;
        });
        open_about(&mut lab.harness, words.open);
        for size in [vec2(1280.0, 800.0), vec2(480.0, 360.0)] {
            lab.harness.set_size(size);
            calm(&mut lab.harness);
            let case = format!("{:?}, text {text} %, {size:?}", words.language);
            let frame = window(&lab.harness, words.title).expect("the window is open");
            let rect =
                |role, label: &'static str| lab.harness.get_by_role_and_label(role, label).rect();
            let title = rect(Role::Heading, words.title);
            let cross = rect(Role::Button, words.close);
            assert!(
                title.left() - frame.left() <= 40.0 && frame.right() - cross.right() <= 40.0,
                "{case}: {title:?} and {cross:?} in {frame:?}"
            );
            assert!(
                title.right() <= cross.left()
                    && title.top() < cross.bottom()
                    && cross.top() < title.bottom(),
                "{case}: not one row: {title:?} and {cross:?}"
            );
        }
    }
}
