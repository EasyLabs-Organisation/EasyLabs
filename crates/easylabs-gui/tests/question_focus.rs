//! A question that waits for an answer puts the keyboard focus on its safe answer at once:
//! "Keep working" for unsaved changes, "Start EasyLabs" at the first start. Enter then does
//! the safe thing, never a loss.

mod common;

use common::{WIDE, fake_core, harness_with, save_settings, scratch_folder, services};
use easylabs_gui::{AreaContext, AreaView, Areas};
use easylabs_workbench::{Area, PaneKind};
use egui::accesskit::Role;
use egui::{Ui, ViewportEvent, ViewportId};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::time::Duration;

/// An area that always holds unsaved work.
struct Unsaved;

impl AreaView for Unsaved {
    fn area(&self) -> Area {
        Area::Data
    }

    fn pane_ui(&mut self, _: &mut Ui, _: PaneKind, _: &mut AreaContext<'_>) {}

    fn has_unsaved(&self) -> bool {
        true
    }
}

#[test]
fn the_question_about_unsaved_changes_starts_on_keep_working() {
    let scratch = scratch_folder("focus-unsaved");
    save_settings(&scratch, |_| {});
    let services = services(fake_core(Duration::ZERO), &scratch);
    let areas = Areas::standard().with(Box::new(Unsaved));
    let mut harness = harness_with(services, areas, WIDE);
    harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    harness.run_steps(3);
    let keep = harness.get_by_role_and_label(Role::Button, "Keep working");
    assert!(
        keep.accesskit_node().is_focused(),
        "the focus is not on \"Keep working\""
    );
}

#[test]
fn the_first_start_starts_on_its_start_button() {
    let scratch = scratch_folder("focus-first-start");
    let services = services(fake_core(Duration::ZERO), &scratch);
    let mut harness = harness_with(services, Areas::standard(), WIDE);
    harness.run_steps(2);
    let start = harness.get_by_role_and_label(Role::Button, "Start EasyLabs");
    assert!(
        start.accesskit_node().is_focused(),
        "the focus is not on \"Start EasyLabs\""
    );
}
