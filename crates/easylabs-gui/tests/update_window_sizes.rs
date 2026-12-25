//! The window "Updates" at every size the program allows, from its smallest (480 × 360)
//! upwards, in English and in German, in every state it shows: each button that ends the
//! window or acts on its answer lies inside the window and on the screen without any
//! scrolling, and every other control is inside once it is scrolled into view. The same at
//! the scales of the interface and sizes of text the settings allow, except where the
//! smallest windows at the largest of them leave no room for the buttons beside a few lines:
//! there every control, the buttons included, is inside once it is scrolled to.
//!
//! Nothing is sent anywhere: the transport answers from memory.

mod common;
mod library_support;
mod self_update_support;
mod update_support;

use easylabs_gui::{App, UpdateNetwork};
use easylabs_i18n::Language;
use easylabs_update::RELEASES_ASKED;
use egui::accesskit::Role;
use egui::{Key, Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{all_labels, calm, click, shows, wait_for, wait_for_text};
use update_support::{
    Gate, Lab, Releases, Reply, ask_for_updates, list, network, network_not_set_up, open, release,
    show_what_changed,
};

const CURRENT: &str = common::VERSION;

/// The smallest size of the window of the program (see `main.rs`).
const SMALLEST: Vec2 = vec2(480.0, 360.0);

/// What may stick out because of rounding.
const SLACK: f32 = 0.5;

/// Every size looked at: each height from the smallest in steps of ten, and some of the
/// usual screens, at the narrowest and a wide width; each width at the smallest and a
/// usual height.
fn sizes() -> Vec<Vec2> {
    let mut heights: Vec<f32> = (0..=14).map(|step| 360.0 + 10.0 * step as f32).collect();
    heights.extend([600.0, 768.0, 900.0, 1080.0]);
    let widths = [480.0, 520.0, 600.0, 800.0, 1280.0];
    let mut sizes = Vec::new();
    for height in &heights {
        for width in [480.0, 1280.0] {
            sizes.push(vec2(width, *height));
        }
    }
    for width in widths {
        for height in [360.0, 768.0] {
            sizes.push(vec2(width, height));
        }
    }
    sizes.sort_by(|a, b| (a.x, a.y).partial_cmp(&(b.x, b.y)).unwrap());
    sizes.dedup();
    sizes
}

/// The words of one language.
struct Words {
    language: Language,
    cancel: &'static str,
    close: &'static str,
    open_page: &'static str,
    retry: &'static str,
}

const ENGLISH: Words = Words {
    language: Language::En,
    cancel: "Cancel",
    close: "Close",
    open_page: "Open download page",
    retry: "Try again",
};

const GERMAN: Words = Words {
    language: Language::De,
    cancel: "Abbrechen",
    close: "Schließen",
    open_page: "Download-Seite öffnen",
    retry: "Noch einmal versuchen",
};

/// Notes of a release longer than any window is high.
fn long_notes() -> String {
    (1..=40)
        .map(|line| format!("- Change number {line}: something that works better now."))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The controls inside the window "Updates": its named group, then each node below it
/// with one of the roles a person acts on.
fn controls(harness: &Harness<'static, App>) -> Vec<(String, Rect)> {
    let Some(group) = harness
        .query_all_by_label("Updates")
        .find(|node| node.accesskit_node().role() == Role::Group)
    else {
        return Vec::new();
    };
    group
        .children_recursive()
        .filter(|node| {
            matches!(
                node.accesskit_node().role(),
                Role::Button | Role::CheckBox | Role::Link | Role::TextInput
            )
        })
        .map(|node| {
            let label = node.accesskit_node().label().unwrap_or_default();
            (label, node.rect())
        })
        .collect()
}

/// Asks to scroll the control `label` of the window "Updates" into view, as a screen reader
/// does; `false` if there is none.
fn scroll_to(harness: &Harness<'static, App>, label: &str) -> bool {
    let Some(group) = harness
        .query_all_by_label("Updates")
        .find(|node| node.accesskit_node().role() == Role::Group)
    else {
        return false;
    };
    match group
        .children_recursive()
        .find(|node| node.accesskit_node().label().as_deref() == Some(label))
    {
        Some(node) => {
            node.scroll_to_me();
            true
        }
        None => false,
    }
}

/// Where the window "Updates" lies.
fn window(harness: &Harness<'static, App>) -> Option<Rect> {
    harness
        .query_all_by_label("Updates")
        .find(|node| node.accesskit_node().role() == Role::Window)
        .map(|node| node.rect())
}

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.min.x >= outer.min.x - SLACK
        && inner.min.y >= outer.min.y - SLACK
        && inner.max.x <= outer.max.x + SLACK
        && inner.max.y <= outer.max.y + SLACK
}

/// Where the text that holds `words` lies, also while it is scrolled out of view.
#[track_caller]
fn place_of(harness: &Harness<'static, App>, words: &str) -> Rect {
    match harness.query_all_by_label_contains(words).next() {
        Some(text) => text.rect(),
        None => panic!("nothing says “{words}”: {:?}", all_labels(harness)),
    }
}

/// What is wrong with the window at `size`: the buttons `actions` must lie inside the
/// window and the screen as they are; every other control must once it is scrolled to.
fn problems(lab: &mut Lab, case: &str, size: Vec2, actions: &[&str]) -> Vec<String> {
    lab.harness.set_size(size);
    // Only the frames the window asks for: a window that needs more to settle shows its
    // buttons in the wrong place until the next event.
    calm(&mut lab.harness);
    // In points: the scale of the interface makes the screen smaller than the window.
    let screen = lab.harness.ctx.content_rect();
    let mut found = Vec::new();
    let Some(frame) = window(&lab.harness) else {
        return vec![format!("{case} at {size:?}: the window is gone")];
    };
    if !inside(frame, screen) {
        found.push(format!(
            "{case} at {size:?}: the window {frame:?} is off the screen"
        ));
    }
    let shown = controls(&lab.harness);
    for action in actions {
        match shown.iter().find(|(label, _)| label == action) {
            None => found.push(format!(
                "{case} at {size:?}: no button “{action}”: {:?}",
                all_labels(&lab.harness)
            )),
            Some((_, rect)) => {
                if !inside(*rect, frame) || !inside(*rect, screen) {
                    found.push(format!(
                        "{case} at {size:?}: “{action}” at {rect:?} lies outside the window {frame:?}"
                    ));
                }
            }
        }
    }
    for (label, _) in shown {
        if actions.contains(&label.as_str()) {
            continue;
        }
        if !scroll_to(&lab.harness, &label) {
            continue;
        }
        calm(&mut lab.harness);
        let Some(frame) = window(&lab.harness) else {
            found.push(format!("{case} at {size:?}: the window is gone"));
            continue;
        };
        let rect = controls(&lab.harness)
            .into_iter()
            .find(|(shown, _)| *shown == label)
            .map(|(_, rect)| rect);
        if let Some(rect) = rect
            && (!inside(rect, frame) || !inside(rect, screen))
        {
            found.push(format!(
                "{case} at {size:?}: “{label}” at {rect:?} lies outside the window {frame:?} even when scrolled to"
            ));
        }
    }
    found
}

/// What is wrong with the window at `size` where it may scroll as a whole: the buttons
/// `actions` must be there, and every control, they included, must lie inside the window
/// and the screen once it is scrolled to.
fn unreached(lab: &mut Lab, case: &str, size: Vec2, actions: &[&str]) -> Vec<String> {
    let mut found = problems(lab, case, size, &[]);
    let shown = controls(&lab.harness);
    for action in actions {
        if !shown.iter().any(|(label, _)| label == action) {
            found.push(format!("{case} at {size:?}: no button “{action}”"));
        }
    }
    found
}

/// Every size for the window of `lab`, which shows `case`.
fn every_size(lab: &mut Lab, case: &str, actions: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for size in sizes() {
        found.extend(problems(lab, case, size, actions));
    }
    found
}

/// A window in `words`' language whose check asks `network`, after a click.
fn asked(test: &str, words: &Words, network: UpdateNetwork) -> Lab {
    asked_at(test, words, network, 100, 100)
}

/// The same with the interface at `scale` percent and its text at `text` percent.
fn asked_at(test: &str, words: &Words, network: UpdateNetwork, scale: u16, text: u16) -> Lab {
    let language = words.language;
    let mut lab = open(test, network, |settings| {
        settings.language = Some(language);
        settings.appearance.scale_percent = scale;
        settings.appearance.text_size_percent = text;
    });
    ask_for_updates(&mut lab.harness);
    lab
}

/// Waits until the window shows an answer: it is open and its button "Cancel" is gone.
fn answered(lab: &mut Lab, words: &Words) {
    let (close, cancel) = (words.close.to_owned(), words.cancel.to_owned());
    wait_for(&mut lab.harness, "the answer", move |harness| {
        let shown = controls(harness);
        shown.iter().any(|(label, _)| *label == close)
            && !shown.iter().any(|(label, _)| *label == cancel)
    });
}

#[track_caller]
fn none(found: Vec<String>) {
    assert!(
        found.is_empty(),
        "{} problems:\n{}",
        found.len(),
        found.join("\n")
    );
}

#[test]
fn asking_keeps_its_button_in_the_window_at_every_size() {
    let mut found = Vec::new();
    for words in [ENGLISH, GERMAN] {
        let gate = Gate::new();
        let releases = Releases::held(vec![Reply::Status(200, list(&[]))], &gate);
        let case = format!("asking {:?}", words.language);
        let mut lab = asked(
            &format!("sizes-asking-{:?}", words.language),
            &words,
            network(&releases),
        );
        wait_for(&mut lab.harness, "the request waits", |_| {
            gate.waiting() == 1
        });
        found.extend(every_size(&mut lab, &case, &[words.cancel]));
        gate.open();
        common::wait_until_idle(&mut lab.harness);
    }
    none(found);
}

#[test]
fn a_newer_version_with_long_notes_keeps_its_buttons_in_the_window_at_every_size() {
    let notes = long_notes();
    let mut found = Vec::new();
    for words in [ENGLISH, GERMAN] {
        let releases = Releases::answering(&[release("v99.0.0", "A long release", &notes)]);
        let case = format!("newer {:?}", words.language);
        let mut lab = asked(
            &format!("sizes-newer-{:?}", words.language),
            &words,
            network(&releases),
        );
        answered(&mut lab, &words);
        found.extend(every_size(&mut lab, &case, &[words.open_page, words.close]));
        show_what_changed(&mut lab.harness);
        let case = format!("{case} with its notes");
        found.extend(every_size(&mut lab, &case, &[words.open_page, words.close]));
        assert!(
            shows(&lab.harness, "Change number 40"),
            "what was opened stays open at every size"
        );
    }
    none(found);
}

/// Nothing in the notes takes the focus, so Tab never leads to their end. The page keys do, as in
/// the other windows with long texts.
#[test]
fn the_keyboard_alone_reaches_the_end_of_long_notes() {
    for size in [common::WIDE, SMALLEST] {
        let releases = Releases::answering(&[release("v99.0.0", "A long release", &long_notes())]);
        let mut lab = asked("sizes-page-keys", &ENGLISH, network(&releases));
        answered(&mut lab, &ENGLISH);
        lab.harness.set_size(size);
        calm(&mut lab.harness);
        show_what_changed(&mut lab.harness);
        let mut press = |key: Key| {
            lab.harness.key_press(key);
            calm(&mut lab.harness);
            let frame = window(&lab.harness).expect("the window stays open");
            (frame, place_of(&lab.harness, "Change number 40"))
        };

        let (frame, start) = press(Key::Home);
        assert!(
            start.bottom() > frame.bottom(),
            "at {size:?} the notes {start:?} go on below the window {frame:?}"
        );
        let (frame, page) = press(Key::PageDown);
        let moved = start.top() - page.top();
        assert!(
            moved > 0.0 && moved < frame.height(),
            "at {size:?} a page is {moved} points and leaves nothing out"
        );
        let (_, back) = press(Key::PageUp);
        assert!((back.top() - start.top()).abs() <= SLACK, "{back:?}");
        let (frame, end) = press(Key::End);
        assert!(
            frame.y_range().contains(end.bottom()),
            "at {size:?} the notes end at {end:?}, outside the window {frame:?}"
        );
    }
}

#[test]
fn a_full_list_without_news_keeps_its_button_in_the_window_at_every_size() {
    let mut entries = vec![release(&format!("v{CURRENT}"), "This one", "")];
    entries.extend((1..RELEASES_ASKED).map(|patch| release(&format!("v0.0.{patch}"), "", "")));
    let mut found = Vec::new();
    for words in [ENGLISH, GERMAN] {
        let releases = Releases::answering(&entries);
        let case = format!("up to date {:?}", words.language);
        let mut lab = asked(
            &format!("sizes-current-{:?}", words.language),
            &words,
            network(&releases),
        );
        answered(&mut lab, &words);
        found.extend(every_size(&mut lab, &case, &[words.close]));
    }
    none(found);
}

#[test]
fn a_failure_keeps_its_buttons_in_the_window_at_every_size() {
    let mut found = Vec::new();
    for words in [ENGLISH, GERMAN] {
        let releases = Releases::new(vec![Reply::Status(503, b"busy".to_vec())]);
        let case = format!("failure {:?}", words.language);
        let mut lab = asked(
            &format!("sizes-failure-{:?}", words.language),
            &words,
            network(&releases),
        );
        answered(&mut lab, &words);
        found.extend(every_size(&mut lab, &case, &[words.retry, words.close]));
    }
    none(found);
}

#[test]
fn not_set_up_and_a_list_without_a_version_keep_their_button_in_the_window_at_every_size() {
    let mut found = Vec::new();
    for words in [ENGLISH, GERMAN] {
        let releases = Releases::answering(&[]);
        let case = format!("not set up {:?}", words.language);
        let mut lab = asked(
            &format!("sizes-not-set-up-{:?}", words.language),
            &words,
            network_not_set_up(&releases),
        );
        answered(&mut lab, &words);
        found.extend(every_size(&mut lab, &case, &[words.close]));

        // Entries, none of them a version that counts: a draft and a name of no version.
        let mut draft = release("v99.0.0", "Draft", "");
        draft["draft"] = serde_json::Value::Bool(true);
        let releases = Releases::answering(&[draft, release("nightly", "Nightly", "")]);
        let case = format!("none that counts {:?}", words.language);
        let mut lab = asked(
            &format!("sizes-none-{:?}", words.language),
            &words,
            network(&releases),
        );
        answered(&mut lab, &words);
        found.extend(every_size(&mut lab, &case, &[words.close]));
    }
    none(found);
}

/// The scales of the interface and sizes of text the settings allow, at their bounds and
/// in between, as (scale, text) in percent.
const LOOKS: [(u16, u16); 6] = [
    (75, 100),
    (125, 100),
    (150, 100),
    (200, 100),
    (100, 200),
    (200, 200),
];

/// The window of the program `size` (in pixels of the screen) in points of the interface
/// at `scale` percent: the larger the scale, the fewer points fit.
fn in_points(size: Vec2, scale: u16) -> Vec2 {
    size * 100.0 / f32::from(scale)
}

/// Whether the buttons must be in view without scrolling at `points` with text at `text`
/// percent: wherever the screen is at least 210 points high with text at its usual size,
/// and at least 360 with text at twice that. Below (the smallest windows at the largest
/// scale) the head and the buttons leave no room for what the window says, and the
/// window may scroll as a whole, buttons included.
fn pinned(points: Vec2, text: u16) -> bool {
    let least = if text > 100 { 360.0 } else { 210.0 };
    points.y >= least
}

#[test]
fn every_control_is_reached_at_every_scale_and_size_of_text() {
    let notes = long_notes();
    // From the largest down: a window that scrolls as a whole stays where it was scrolled
    // to, and a smaller size after it would show its buttons only because a check before
    // scrolled to them.
    let sizes = [
        vec2(1280.0, 800.0),
        vec2(640.0, 480.0),
        vec2(480.0, 420.0),
        SMALLEST,
    ];
    let mut found = Vec::new();
    for words in [ENGLISH, GERMAN] {
        for (scale, text) in LOOKS {
            let newer = Releases::answering(&[release("v99.0.0", "A long release", &notes)]);
            let failure = Releases::new(vec![Reply::Status(503, b"busy".to_vec())]);
            for (state, releases, actions) in [
                ("newer", newer, [words.open_page, words.close]),
                ("failure", failure, [words.retry, words.close]),
            ] {
                let case = format!(
                    "{state} {:?} at {scale} % with text at {text} %",
                    words.language
                );
                let mut lab = asked_at(
                    &format!("looks-{state}-{:?}-{scale}-{text}", words.language),
                    &words,
                    network(&releases),
                    scale,
                    text,
                );
                answered(&mut lab, &words);
                if state == "newer" {
                    show_what_changed(&mut lab.harness);
                }
                let zoom = lab.harness.ctx.zoom_factor();
                assert!(
                    (zoom * 100.0 - f32::from(scale)).abs() < 0.5,
                    "{case}: zoom {zoom}"
                );
                for size in sizes {
                    let points = in_points(size, scale);
                    if pinned(points, text) {
                        found.extend(problems(&mut lab, &case, points, &actions));
                    } else {
                        found.extend(unreached(&mut lab, &case, points, &actions));
                    }
                }
            }
        }
    }
    none(found);
}

#[test]
fn a_window_narrowed_by_a_small_screen_widens_again() {
    let releases = Releases::answering(&[release("v99.0.0", "A release", "Notes.")]);
    let mut lab = asked_at("sizes-widens", &ENGLISH, network(&releases), 200, 100);
    answered(&mut lab, &ENGLISH);
    let mut widths = Vec::new();
    for size in [vec2(1280.0, 800.0), SMALLEST, vec2(1280.0, 800.0)] {
        let points = in_points(size, 200);
        lab.harness.set_size(points);
        calm(&mut lab.harness);
        let width = window(&lab.harness).map_or(0.0, |rect| rect.width());
        widths.push((points.x, width));
    }
    // 440 points where the screen has room, else the width of the screen.
    let expected = [440.0, 240.0, 440.0];
    assert!(
        widths
            .iter()
            .zip(expected)
            .all(|((_, width), want)| (width - want).abs() <= 1.0),
        "{widths:?}"
    );
}

#[test]
fn the_sizes_start_at_the_smallest_window() {
    let sizes = sizes();
    assert_eq!(sizes.first(), Some(&SMALLEST));
    assert!(
        sizes
            .iter()
            .all(|size| size.x >= SMALLEST.x && size.y >= SMALLEST.y)
    );
    assert!(sizes.len() >= 40, "{}", sizes.len());
}

/// The states of the window on the way to a newer version with one click.
mod one_click {
    use super::self_update_support::{self, Began, Home, NEWER, text_about};
    use super::*;
    use easylabs_update::InstallError;
    use self_update_support::parts::{TestSignatures, sha256};
    use std::sync::Arc;

    /// How far the window is, or where the way ends.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Step {
        Offered,
        ByHand,
        NotTaken,
        GettingReady,
        Ready,
        DidNotHappen,
    }

    impl Step {
        const ALL: [Self; 6] = [
            Self::Offered,
            Self::ByHand,
            Self::NotTaken,
            Self::GettingReady,
            Self::Ready,
            Self::DidNotHappen,
        ];

        /// "Update now" and "Not now" in the language of `words`.
        fn answers(words: &Words) -> [&'static str; 2] {
            match words.language {
                Language::En => ["Update now", "Not now"],
                Language::De => ["Jetzt aktualisieren", "Jetzt nicht"],
            }
        }

        /// The buttons below what the window says.
        fn actions(self, words: &Words) -> Vec<&'static str> {
            let [now, later] = Self::answers(words);
            match self {
                Self::Offered => vec![now, words.close],
                Self::ByHand => vec![words.open_page, words.close],
                Self::NotTaken => vec![words.close],
                Self::GettingReady => vec![words.cancel],
                Self::Ready => vec![now, later],
                Self::DidNotHappen => vec![words.retry, words.close],
            }
        }

        /// An EasyLabs that gets this far. Its load stops at `gate` where the window is to be
        /// seen while it loads.
        fn home(self, gate: &Arc<Gate>) -> Home {
            let mut home = Home::new("sizes");
            let package = &home.files.package;
            let changes = format!("## What is new\n{}\n", long_notes());
            let text = text_about(NEWER, package.len(), &sha256(package), &changes);
            home.files.signed = Some(TestSignatures::OURS.sign(&text));
            match self {
                Self::Offered | Self::Ready => {}
                Self::ByHand => home.began = Began::Alone(Err(InstallError::SelfBuilt), None),
                Self::NotTaken => home.files.signed = None,
                Self::GettingReady => home.files.gate = Some(Arc::clone(gate)),
                Self::DidNotHappen => home.machine.free = 0,
            }
            home
        }

        /// Clicks until the window of `lab` shows this.
        fn reach(self, lab: &mut self_update_support::Lab, words: &Words, gate: &Gate) {
            let [now, _] = Self::answers(words);
            if self == Self::NotTaken {
                ask_for_updates(&mut lab.harness);
                let refused = lab
                    .harness
                    .state()
                    .texts()
                    .format("update.not_taken", &[("version", NEWER)]);
                wait_for_text(&mut lab.harness, &refused);
                return;
            }
            lab.ask();
            match self {
                Self::NotTaken => {}
                Self::Offered | Self::ByHand => show_what_changed(&mut lab.harness),
                Self::GettingReady => {
                    click(&mut lab.harness, now);
                    wait_for(&mut lab.harness, "half of it is there", |_| {
                        gate.waiting() == 1
                    });
                }
                Self::Ready => {
                    lab.press(now);
                    lab.wait_for_close();
                    calm(&mut lab.harness);
                }
                Self::DidNotHappen => {
                    click(&mut lab.harness, now);
                    wait_for_button(&mut lab.harness, words.retry);
                }
            }
        }
    }

    /// Waits until the window has the button `button`.
    #[track_caller]
    fn wait_for_button(harness: &mut Harness<'static, App>, button: &'static str) {
        wait_for(harness, button, move |harness| {
            controls(harness).iter().any(|(label, _)| label == button)
        });
    }

    #[test]
    fn every_step_keeps_its_buttons_in_the_window() {
        // From the largest down, as above.
        let sizes = [
            vec2(1280.0, 800.0),
            vec2(640.0, 480.0),
            vec2(480.0, 420.0),
            SMALLEST,
        ];
        let mut found = Vec::new();
        for words in [ENGLISH, GERMAN] {
            for (scale, text) in [(100, 100), (200, 100), (200, 200)] {
                for step in Step::ALL {
                    let case = format!(
                        "{step:?} {:?} at {scale} % with text at {text} %",
                        words.language
                    );
                    let gate = Gate::new();
                    let mut lab = step.home(&gate).open(|settings| {
                        settings.language = Some(words.language);
                        settings.appearance.scale_percent = scale;
                        settings.appearance.text_size_percent = text;
                    });
                    step.reach(&mut lab, &words, &gate);
                    // The folder of that EasyLabs stays until the end of this turn.
                    let self_update_support::Lab {
                        opener, harness, ..
                    } = lab;
                    let mut lab = Lab { opener, harness };
                    let actions = step.actions(&words);
                    for size in sizes {
                        let points = in_points(size, scale);
                        if pinned(points, text) {
                            found.extend(problems(&mut lab, &case, points, &actions));
                        } else {
                            found.extend(unreached(&mut lab, &case, points, &actions));
                        }
                    }
                    gate.open();
                    common::wait_until_idle(&mut lab.harness);
                }
            }
        }
        none(found);
    }
}
