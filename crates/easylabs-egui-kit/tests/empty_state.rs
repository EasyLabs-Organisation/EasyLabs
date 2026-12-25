//! An empty place says what is missing and offers the way on: one named group, all of it inside
//! the window at every size of the text.

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{
    assert_idle, assert_named, drawn_rows, harness_with_settings, harness_with_theme,
    rows_on_each_other, test_settings,
};
use easylabs_egui_kit::{Icon, TextSize, ThemeSettings, empty_state, primary_button};
use easylabs_theme::{Scale, ThemeKind};
use egui::accesskit::Role;
use egui::{Pos2, Rect};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const TITLE: &str = "No data to train with yet";
const TEXT: &str = "Add a text file, or drag one into this window. After that the training \
                    can begin right away.";

#[test]
fn an_empty_place_is_one_group_with_its_heading_and_its_way_on() {
    let mut harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        SMALL,
        0,
        |ui, clicks: &mut i32| {
            let add = empty_state(ui, Icon::Data, TITLE, TEXT, |ui| {
                primary_button(ui, "Add a text file")
            });
            *clicks += i32::from(add.clicked());
        },
    );
    let group = harness.get_by_role_and_label(Role::Group, TITLE);
    assert_eq!(group.accesskit_node().description().as_deref(), Some(TEXT));
    let heading = harness.get_by_role_and_label(Role::Heading, TITLE);
    assert!(group.rect().contains_rect(heading.rect()));
    harness
        .get_by_role_and_label(Role::Button, "Add a text file")
        .click();
    harness.run();
    assert_eq!(*harness.state(), 1);
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn an_empty_place_without_a_way_on_has_no_button_and_no_description() {
    let harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        empty_state(ui, Icon::Text, "Nothing is chosen", "", |_| {});
    });
    let group = harness.get_by_role_and_label(Role::Group, "Nothing is chosen");
    assert_eq!(group.accesskit_node().description(), None);
    assert!(harness.query_by_role(Role::Button).is_none());
}

#[test]
fn it_stands_in_the_middle_and_inside_the_window_at_every_size() {
    for percent in [85, 100, 150, 200] {
        for width in [280.0, 480.0, 1200.0] {
            let settings = ThemeSettings {
                text_size: TextSize::new(percent).unwrap(),
                ..test_settings(ThemeKind::Light, Scale::default())
            };
            let mut harness = harness_with_settings(settings, [width, 900.0], (), |ui, ()| {
                empty_state(ui, Icon::Data, TITLE, TEXT, |ui| primary_button(ui, "Go"));
            });
            harness.run();
            let place = format!("{percent} % in {width}");
            let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 900.0));
            let button = harness.get_by_role_and_label(Role::Button, "Go").rect();
            assert!(window.contains_rect(button), "{place}: {button:?}");
            let rows = drawn_rows(&harness, |_| false);
            assert!(rows.len() >= 4, "{place}: {rows:?}");
            for row in &rows {
                assert!(window.contains_rect(row.ink), "{place}: {row:?}");
                let aside = (row.ink.center().x - window.center().x).abs();
                assert!(aside < 4.0, "{place}: {row:?} is not in the middle");
            }
            let met = rows_on_each_other(&rows, 1.0);
            assert!(met.is_empty(), "{place}: {met:?}");
        }
    }
}
