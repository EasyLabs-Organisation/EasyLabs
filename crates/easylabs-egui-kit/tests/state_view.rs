//! Empty, loading and error state of an area.

mod common;

use common::{SMALL, sample_card, texts};
use easylabs_egui_kit::testing::{assert_idle, assert_named, drawn_rows, harness_with_theme};
use easylabs_egui_kit::{
    CardContent, StateResponse, ViewState, set_loading_delay, set_texts, state_view,
};
use easylabs_i18n::Language;
use easylabs_theme::{Scale, ThemeKind};
use egui::ViewportId;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::time::Duration;

/// What a state view reported, frame by frame.
#[derive(Default)]
struct Seen {
    action: u32,
    cancel: u32,
    card_action: Option<usize>,
}

impl Seen {
    fn add(&mut self, response: &StateResponse) {
        self.action += u32::from(response.action);
        self.cancel += u32::from(response.cancel);
        if response.card_action.is_some() {
            self.card_action = response.card_action;
        }
    }
}

fn harness_for(state: impl Fn() -> ViewState<'static> + 'static) -> Harness<'static, Seen> {
    harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        Seen::default(),
        move |ui, seen| {
            let response = state_view(ui, state());
            seen.add(&response);
        },
    )
}

#[test]
fn the_empty_state_names_itself_and_offers_its_action() {
    let mut harness = harness_for(|| ViewState::Empty {
        title: "No run yet",
        hint: "Start one and its loss curve appears here.",
        action: Some("Start run"),
    });
    let group = harness.get_by_role_and_label(Role::Group, "No run yet");
    assert_eq!(
        group.accesskit_node().description().as_deref(),
        Some("Start one and its loss curve appears here.")
    );
    harness.get_by_label("Start one and its loss curve appears here.");
    harness
        .get_by_role_and_label(Role::Button, "Start run")
        .click();
    harness.run();
    assert_eq!(harness.state().action, 1);
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn an_empty_state_without_action_has_no_button() {
    let harness = harness_for(|| ViewState::Empty {
        title: "Nothing here yet.",
        hint: "Open a project.",
        action: None,
    });
    harness.get_by_role_and_label(Role::Group, "Nothing here yet.");
    assert!(harness.query_by_role(Role::Button).is_none());
}

#[test]
fn the_loading_state_shows_progress_and_its_cancel_button_reports_the_click() {
    let cancel = texts(Language::En).cancel;
    let mut harness = harness_for(|| ViewState::Loading {
        label: "Loading the project",
        progress: Some(0.25),
        cancel: true,
    });
    harness.get_by_role_and_label(Role::Group, "Loading the project");
    let bar = harness.get_by_role_and_label(Role::ProgressIndicator, "Loading the project");
    assert_eq!(bar.accesskit_node().numeric_value(), Some(25.0));
    harness.get_by_role_and_label(Role::Button, &cancel).click();
    harness.run();
    assert_eq!(harness.state().cancel, 1);
    assert_eq!(harness.state().action, 0);
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn the_loading_state_without_end_and_without_cancel_is_quiet() {
    let mut harness = harness_for(|| ViewState::Loading {
        label: "Reading",
        progress: None,
        cancel: false,
    });
    let bar = harness.get_by_role_and_label(Role::ProgressIndicator, "Reading");
    assert_eq!(bar.accesskit_node().numeric_value(), None);
    assert!(harness.query_by_role(Role::Button).is_none());
    // With motion reduced (as in every test) the bar does not move, so nothing repaints.
    assert_idle(&mut harness);
}

#[test]
fn the_error_state_is_the_message_card() {
    let card: &'static CardContent = Box::leak(Box::new(sample_card()));
    let mut harness = harness_for(move || ViewState::Error(card));
    harness.get_by_role_and_label(Role::Group, "Shapes do not fit");
    harness
        .get_by_role_and_label(Role::Button, "Insert adapter")
        .click();
    harness.run();
    assert_eq!(harness.state().card_action, Some(1));
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn the_texts_of_the_kit_follow_the_language() {
    let german = texts(Language::De);
    let mut harness = harness_for(|| ViewState::Loading {
        label: "Lädt",
        progress: Some(0.5),
        cancel: true,
    });
    let english = texts(Language::En);
    harness.get_by_role_and_label(Role::Button, &english.cancel);

    set_texts(&harness.ctx, german.clone());
    harness.run();
    assert_ne!(german.cancel, english.cancel);
    harness.get_by_role_and_label(Role::Button, &german.cancel);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, &english.cancel)
            .is_none()
    );
}

/// Whether the last frame painted a line that begins with `text`.
fn painted<S>(harness: &Harness<'_, S>, text: &str) -> bool {
    drawn_rows(harness, |_| false)
        .iter()
        .any(|row| row.text.starts_with(text))
}

/// Most of what is read is there within a moment. A line and a bar that come and go again are
/// seen as a flash, and what stands below them must not move when they do come.
#[test]
fn loading_shows_only_once_it_takes_longer_than_a_moment() {
    let delay = Duration::from_secs(2);
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        (true, 0),
        move |ui, (loading, frames)| {
            set_loading_delay(ui.ctx(), delay);
            if *loading {
                // A label that says how far it is changes with every frame.
                *frames += 1;
                let label = format!("Reading {frames}");
                state_view(
                    ui,
                    ViewState::Loading {
                        label: &label,
                        progress: None,
                        cancel: true,
                    },
                );
            }
            ui.label("Below");
        },
    );
    let below = harness.get_by_label("Below").rect();
    let mut without = 0;
    while !painted(&harness, "Reading") {
        without += 1;
        assert!(without < 20, "what takes longer is said");
        let wake = harness.output().viewport_output[&ViewportId::ROOT].repaint_delay;
        assert!(
            wake <= delay,
            "the window comes back for it by itself: {wake:?}"
        );
        harness.step();
    }
    assert!(without >= 2, "it showed at once: {without}");
    assert_eq!(harness.get_by_label("Below").rect(), below);

    // The next time begins anew.
    harness.state_mut().0 = false;
    harness.step();
    harness.state_mut().0 = true;
    harness.step();
    assert!(!painted(&harness, "Reading"));
    assert!(painted(&harness, "Below"));
}

#[test]
fn what_the_person_just_asked_for_shows_at_once() {
    let mut harness = harness_for(|| ViewState::Working {
        label: "Starting the run",
        progress: None,
        cancel: true,
    });
    set_loading_delay(&harness.ctx, Duration::from_secs(60));
    harness.step();
    assert!(painted(&harness, "Starting the run"));
    harness.get_by_role_and_label(Role::Group, "Starting the run");
    let cancel = texts(Language::En).cancel;
    harness.get_by_role_and_label(Role::Button, &cancel).click();
    harness.run();
    assert_eq!(harness.state().cancel, 1);
    assert_named(&harness);
    assert_idle(&mut harness);
}
