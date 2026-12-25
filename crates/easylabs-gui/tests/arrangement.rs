//! The arrangements Simple and Expert: switched at once, panes fixed in Simple, movable in
//! Expert, and an expert arrangement survives a restart.

mod common;

use common::{WIDE, fake_core, harness, save_settings, scratch_folder, services, wait_until_idle};
use easylabs_egui_kit::testing::region_rect;
use easylabs_egui_kit::theme_of;
use easylabs_workbench::{Area, Arrangement, DockLayout, Navigation, ThemeChoice};
use egui::accesskit::Role;
use egui::{Color32, Pos2, Shape, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::time::Duration;

/// A project that was opened last, in a folder that is nowhere: Start has a pane for it beside
/// the main one.
fn last_project() -> Vec<String> {
    vec!["Q:/nowhere/old-project".to_owned()]
}

/// Takes the pane `title` by the middle of its header and drops it at `target`.
fn drag_pane(harness: &mut Harness<'_, easylabs_gui::App>, title: &str, target: Pos2) {
    let pane = region_rect(harness, title).expect("the pane is shown");
    let grab = pos2(pane.center().x, pane.top() + 12.0);
    harness.hover_at(grab);
    harness.run();
    harness.drag_at(grab);
    harness.run_steps(2);
    harness.hover_at(grab + (target - grab) * 0.5);
    harness.run_steps(2);
    harness.hover_at(target);
    harness.run_steps(2);
    harness.drop_at(target);
    harness.run_steps(2);
    // In Expert the new arrangement is saved in the background.
    wait_until_idle(harness);
}

#[test]
fn simple_and_expert_switch_at_once_in_the_view_popup() {
    let scratch = scratch_folder("switch");
    save_settings(&scratch, |settings| {
        settings.workspace.navigation = Navigation::TopBar;
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    for (role, label) in [
        (Role::Button, "View"),
        (Role::DisclosureTriangle, "More options"),
        (Role::Button, "Free (expert)"),
    ] {
        harness.get_by_role_and_label(role, label).scroll_to_me();
        harness.run();
        harness.get_by_role_and_label(role, label).click();
        wait_until_idle(&mut harness);
    }
    assert_eq!(harness.state().state().arrangement, Arrangement::Expert);
    assert_eq!(
        harness.state().settings().workspace.arrangement,
        Arrangement::Expert
    );
    harness
        .get_by_role_and_label(Role::Button, "Simple")
        .click();
    wait_until_idle(&mut harness);
    assert_eq!(harness.state().state().arrangement, Arrangement::Simple);
}

#[test]
fn in_simple_a_pane_stays_where_it_is() {
    let scratch = scratch_folder("simple-fixed");
    save_settings(&scratch, |settings| {
        settings.recent_projects = last_project();
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    let before = region_rect(&harness, "Recent projects").unwrap();
    let templates = region_rect(&harness, "Learn and begin").unwrap();
    drag_pane(
        &mut harness,
        "Recent projects",
        pos2(templates.left() + 30.0, templates.center().y),
    );
    let after = region_rect(&harness, "Recent projects").unwrap();
    assert_eq!(before, after);
    assert_eq!(
        harness.state().dock_layout(Area::Start),
        DockLayout::default_for(Area::Start, Arrangement::Simple)
    );
}

/// The line once had the ground of the headers, which is hardly to be told from the ground of
/// the panes.
#[test]
fn a_line_like_every_other_edge_runs_between_two_panes() {
    for theme in [
        ThemeChoice::Light,
        ThemeChoice::Dark,
        ThemeChoice::HighContrast,
    ] {
        for arrangement in [Arrangement::Simple, Arrangement::Expert] {
            let scratch = scratch_folder(&format!("line-{theme:?}-{arrangement:?}"));
            save_settings(&scratch, |settings| {
                settings.appearance.theme = theme;
                settings.workspace.arrangement = arrangement;
                settings.recent_projects = last_project();
            });
            let harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
            let left = region_rect(&harness, "Learn and begin").expect("the pane on the left");
            let right = region_rect(&harness, "Recent projects").expect("the pane on the right");
            let between = (left.right() + right.left()) / 2.0;
            let lines: Vec<Color32> = harness
                .output()
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    Shape::LineSegment { points, stroke }
                        if points.iter().all(|point| (point.x - between).abs() < 2.0) =>
                    {
                        Some(stroke.color)
                    }
                    _ => None,
                })
                .collect();
            let edge = theme_of(&harness.ctx).color(easylabs_theme::Role::Border);
            assert_eq!(lines, [edge], "{theme:?}, {arrangement:?}");
        }
    }
}

#[test]
fn an_expert_arrangement_survives_a_restart() {
    let scratch = scratch_folder("expert-restart");
    save_settings(&scratch, |settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    let before = region_rect(&harness, "Recent projects").unwrap();
    let templates = region_rect(&harness, "Learn and begin").unwrap();
    drag_pane(
        &mut harness,
        "Recent projects",
        pos2(templates.left() + 30.0, templates.center().y),
    );
    let after = region_rect(&harness, "Recent projects").unwrap();
    assert!(
        (after.center() - before.center()).length() > 100.0,
        "the pane did not move: {before:?} -> {after:?}"
    );
    let moved = harness.state().dock_layout(Area::Start);
    assert_ne!(
        moved,
        DockLayout::default_for(Area::Start, Arrangement::Expert)
    );
    wait_until_idle(&mut harness);
    drop(harness);

    let again = common::harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    assert_eq!(again.state().dock_layout(Area::Start), moved);
    let shown = region_rect(&again, "Recent projects").unwrap();
    assert!((shown.center() - after.center()).length() < 2.0);
}
