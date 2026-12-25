//! The area Library, for everyone: a change of language shows at once with numbers in the
//! form of the language; the Tab key reaches every control; a small window at the largest
//! size cuts no text off at the side; comparison pictures of the main states in light and
//! dark.

mod common;
mod library_support;

use common::scratch_folder;
use easylabs_egui_kit::testing::assert_named;
use easylabs_workbench::ThemeChoice;
use egui::{Key, accesskit::Role, vec2};
use egui_kittest::SnapshotResults;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{
    Lab, all_labels, catalog, click, load_catalog, settle, shows, standard_entries, wait_for_text,
};

fn lab_with_standard_catalog(test: &str) -> Lab {
    let lab = Lab::new(scratch_folder(test));
    let entries = standard_entries();
    lab.source.publish(&catalog(2, &entries));
    lab.source.put_all(&entries);
    lab
}

#[test]
fn a_new_language_changes_the_area_at_once_with_numbers_in_its_form() {
    let lab = lab_with_standard_catalog("library-language");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    click(&mut harness, "Short stories · ");
    library_support::expect(&harness, "Size: 293 KB (300,000 bytes)");
    click(&mut harness, "View");
    harness
        .get_by_role_and_label(Role::Button, "Deutsch")
        .click();
    library_support::calm(&mut harness);
    for german in [
        "Komponenten",
        "Rechner",
        "Katalog von der Quelle herunterladen",
        "Größe: 293 KB (300.000 Bytes)",
        "Dem stimmst du zu",
        "Short stories (de) · Nicht installiert",
        "Bibliothek",
        "Einzelheiten",
    ] {
        assert!(shows(&harness, german), "{german}");
    }
    for english in [
        "Download the catalog from the source",
        "What you agree to",
        "Not installed",
    ] {
        assert!(!shows(&harness, english), "{english} is left");
    }
}

/// Whoever hears the window goes from part to part by its headings.
#[test]
fn the_parts_of_the_area_have_headings_for_a_screen_reader() {
    let lab = lab_with_standard_catalog("library-headings");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    click(&mut harness, "Short stories · ");
    for title in ["Data · 1", "Short stories", "What you agree to"] {
        harness.get_by_role_and_label(Role::Heading, title);
    }
    click(&mut harness, "Computer");
    wait_for_text(&mut harness, "Your computer can train");
    harness.get_by_role_and_label(Role::Heading, "Devices");
}

/// The label of the node that has the keyboard focus.
fn focused(harness: &egui_kittest::Harness<'static, easylabs_gui::App>) -> Option<String> {
    harness
        .root()
        .children_recursive()
        .find(|node| node.accesskit_node().is_focused())
        .and_then(|node| node.accesskit_node().label())
}

#[test]
fn the_tab_key_reaches_every_control_of_the_area() {
    let lab = lab_with_standard_catalog("library-tab");
    let mut harness = lab.open();
    load_catalog(&mut harness);
    click(&mut harness, "Tiny model · ");
    let mut reached = Vec::new();
    for _ in 0..120 {
        harness.key_press(Key::Tab);
        library_support::calm(&mut harness);
        if let Some(label) = focused(&harness) {
            reached.push(label);
        }
    }
    for wanted in [
        "Components",
        "Computer",
        "Download the catalog from the source",
        "Detect this computer",
        "Search components",
        "Show Compute",
        "Show Extensions",
        "Updates",
        "Tiny model · Not installed",
        "Open the source in the browser",
        "Install without knowing whether it fits",
    ] {
        assert!(
            reached.iter().any(|label| label.contains(wanted)),
            "Tab reaches “{wanted}”; reached: {reached:?}"
        );
    }
}

#[test]
fn a_small_window_at_the_largest_size_cuts_no_text_off_at_the_side() {
    let lab = lab_with_standard_catalog("library-small");
    let mut harness = lab.open_with(vec2(560.0, 600.0), |settings| {
        settings.appearance.scale_percent = 200;
        settings.appearance.text_size_percent = 200;
    });
    load_catalog(&mut harness);
    click(&mut harness, "Tiny model · ");
    // A narrow window shows one pane at a time, as tabs.
    harness
        .get_by_role_and_label(Role::Button, "Details")
        .click();
    library_support::calm(&mut harness);
    // Measured against the window: a pane grows with what it holds, so its own edge proves
    // nothing.
    let window = harness.ctx.content_rect();
    let region = harness.get_by_role_and_label(Role::Region, "Details");
    let mut checked = 0;
    for node in std::iter::once(region).chain(region.children_recursive()) {
        if node.accesskit_node().role() == Role::ScrollBar
            || node.accesskit_node().bounding_box().is_none()
        {
            continue;
        }
        let rect = node.rect();
        let label = node.accesskit_node().label().unwrap_or_default();
        assert!(
            rect.max.x <= window.max.x + 1.0,
            "“{label}” ends at {} beyond the window, which ends at {}",
            rect.max.x,
            window.max.x
        );
        checked += 1;
    }
    assert!(checked > 20, "the pane holds the offer ({checked} nodes)");
    assert_named(&harness);
}

/// Fails if a label shows a key in place of its text.
#[track_caller]
fn no_missing_text(harness: &egui_kittest::Harness<'static, easylabs_gui::App>) {
    let missing: Vec<String> = all_labels(harness)
        .into_iter()
        .filter(|label| label.contains("[missing text"))
        .collect();
    assert!(missing.is_empty(), "labels without their text: {missing:?}");
}

#[test]
fn comparison_pictures_of_the_main_states_in_light_and_dark() {
    let mut results = SnapshotResults::new();
    for (theme, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        let lab = lab_with_standard_catalog(&format!("library-pictures-{name}"));
        let mut harness = lab.open_with(common::WIDE, |settings| settings.appearance.theme = theme);
        load_catalog(&mut harness);
        click(&mut harness, "Detect this computer");
        wait_for_text(&mut harness, "Detected: Windows");
        click(&mut harness, "Tiny model · ");
        no_missing_text(&harness);
        common::pictures::compare(&mut results, &mut harness, &format!("library_offer_{name}"));

        click(&mut harness, "Install (25 B)");
        wait_for_text(&mut harness, "Tiny model 1.0.0 is installed");
        click(&mut harness, "Remove…");
        wait_for_text(&mut harness, "Yes, remove");
        settle(&mut harness);
        no_missing_text(&harness);
        common::pictures::compare(
            &mut results,
            &mut harness,
            &format!("library_remove_preview_{name}"),
        );

        lab.source
            .put("models.large", "1.0.0", "large.bin", b"LARGE");
        click(&mut harness, "Keep everything as it is");
        click(&mut harness, "Large model · ");
        click(&mut harness, "Install (5 B)");
        wait_for_text(&mut harness, "Large model: the change failed");
        no_missing_text(&harness);
        common::pictures::compare(&mut results, &mut harness, &format!("library_error_{name}"));

        click(&mut harness, "Computer");
        click(&mut harness, "Test Graphics · ");
        no_missing_text(&harness);
        common::pictures::compare(
            &mut results,
            &mut harness,
            &format!("library_computer_{name}"),
        );
    }
}
