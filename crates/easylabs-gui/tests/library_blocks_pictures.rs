//! Comparison pictures of the blocks of a project in the area Library: a rejected block with
//! the place of its fault, a variant beside its original, a built-in block without a source,
//! a folder from elsewhere, and the question about a new block; in English and in German, light
//! and dark.

mod blocks_support;
mod common;
mod library_support;

use blocks_support::Window;
use easylabs_i18n::Language;
use easylabs_ir::BlockId;
use easylabs_workbench::{AppSettings, ThemeChoice};
use egui_kittest::SnapshotResults;
use library_support::{all_labels, calm, click, wait_for_text};

/// The settings of a picture.
fn look(language: Language, theme: ThemeChoice) -> impl FnOnce(&mut AppSettings) {
    move |settings| {
        settings.language = Some(language);
        settings.appearance.theme = theme;
    }
}

/// Takes the pointer off the window, so that no control shows as hovered, and draws the
/// picture `name`.
fn picture(window: &mut Window, results: &mut SnapshotResults, name: &str) {
    window.harness.event(egui::Event::PointerGone);
    calm(&mut window.harness);
    let missing: Vec<String> = all_labels(&window.harness)
        .into_iter()
        .filter(|label| label.contains("[missing"))
        .collect();
    assert!(missing.is_empty(), "labels without their text: {missing:?}");
    common::pictures::compare(results, &mut window.harness, name);
}

#[test]
fn pictures_of_a_rejected_block_and_of_a_block_without_a_source() {
    let mut results = SnapshotResults::new();
    let english = look(Language::En, ThemeChoice::Light);
    let mut window = Window::open_nowhere("pic-blocks-rejected", "Blocks", english, |_, _| {});
    click(&mut window.harness, "Broken");
    picture(&mut window, &mut results, "library_blocks_rejected_en");

    let german = look(Language::De, ThemeChoice::Light);
    let mut window = Window::open_nowhere("pic-blocks-built-in", "Bausteine", german, |_, _| {});
    click(&mut window.harness, "Linear");
    picture(&mut window, &mut results, "library_blocks_built_in_de");
}

#[test]
fn pictures_of_a_variant_and_of_a_folder_from_elsewhere() {
    let mut results = SnapshotResults::new();
    let german = look(Language::De, ThemeChoice::Dark);
    let mut window = Window::open_nowhere("pic-blocks-variant", "Bausteine", german, |_, _| {});
    click(&mut window.harness, "Leaky rectifier");
    click(&mut window.harness, "Variante anlegen");
    wait_for_text(&mut window.harness, "(my.leaky_variant_1) ·");
    let variant = BlockId::new("my.leaky_variant_1");
    let text = "relu(x) - 0.5 * relu(-x)";
    assert!(window.core.edit_source(&window.folder, &variant, text));
    window.look_again("+ relu(x) - 0.5 * relu(-x)");
    picture(&mut window, &mut results, "library_blocks_variant_dark_de");

    let english = look(Language::En, ThemeChoice::Dark);
    let mut window =
        Window::open_nowhere("pic-blocks-foreign", "Blocks", english, |core, folder| {
            assert!(core.withdraw_approval(folder));
        });
    click(&mut window.harness, "Leaky rectifier");
    picture(&mut window, &mut results, "library_blocks_foreign_dark_en");
}

#[test]
fn a_picture_of_the_question_about_a_new_block() {
    let mut results = SnapshotResults::new();
    let german = look(Language::De, ThemeChoice::Light);
    let mut window = Window::open_nowhere("pic-blocks-new", "Bausteine", german, |_, _| {});
    click(&mut window.harness, "Neuer Baustein …");
    picture(&mut window, &mut results, "library_blocks_new_de");
}
