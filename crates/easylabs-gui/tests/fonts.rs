//! The typefaces of `assets/fonts`: the program finds them from its own folder, reads
//! them through its `FontStore`, and egui draws with them.

use easylabs_gui::{
    BundledFonts, FontFile, FontStore, FontUse, HEADING_FAMILY, STRONG_FAMILY, font_definitions,
};
use egui::FontFamily;
use std::path::{Path, PathBuf};

/// `assets/fonts` of this workspace.
fn bundle_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/fonts")
        .canonicalize()
        .expect("assets/fonts exists")
}

/// The names of the fonts that have `character` in `family`, once egui has the fonts.
fn fonts_with(fonts: &[FontFile], family: FontFamily, character: char) -> Vec<String> {
    let ctx = egui::Context::default();
    ctx.set_fonts(font_definitions(fonts));
    // Fonts exist from the first pass on. Nothing is painted, so the textures of the pass
    // are dropped on purpose.
    let mut output = ctx.run_ui(egui::RawInput::default(), |_ui| {});
    output.textures_delta.clear();
    ctx.fonts_mut(|view| {
        view.characters(&family)
            .get(&character)
            .cloned()
            .unwrap_or_default()
    })
}

#[test]
fn a_program_below_the_workspace_finds_the_bundled_fonts() {
    // `cargo test` puts this program in `target/…`, as `cargo build` puts the window
    // program; from there `BundledFonts::beside_program` looks upwards for `assets/fonts`.
    // A build folder elsewhere (`CARGO_TARGET_DIR`) or `EASYLABS_FONTS` set by the person
    // running the tests leaves nothing to check here: that is said, not counted as a failure.
    if std::env::var_os("EASYLABS_FONTS").is_some() {
        not_checked("EASYLABS_FONTS is set, so the search beside the program is not tried");
        return;
    }
    let program = std::env::current_exe().unwrap().canonicalize().unwrap();
    let source = bundle_folder().join("../..").canonicalize().unwrap();
    if !program.starts_with(&source) {
        not_checked(&format!(
            "the test program {} lies outside {} (a build folder of its own), so the search \
             beside the program is not tried",
            program.display(),
            source.display()
        ));
        return;
    }
    let found = BundledFonts::beside_program().expect("a folder assets/fonts is found");
    assert_eq!(found.folder().canonicalize().unwrap(), bundle_folder());
}

#[test]
fn the_bundle_reads_a_font_for_text_one_that_stands_out_and_one_for_code() {
    let fonts = BundledFonts::new(bundle_folder())
        .load()
        .expect("the fonts are read");
    let found: Vec<(&str, FontUse)> = fonts
        .iter()
        .map(|font| (font.name.as_str(), font.used_for))
        .collect();
    assert_eq!(
        found,
        [
            ("inter", FontUse::Text),
            ("inter-semibold", FontUse::Strong),
            ("jetbrains-mono", FontUse::Code),
        ]
    );
    for font in &fonts {
        // Every file starts as a TrueType font does.
        assert_eq!(
            font.bytes.get(..4),
            Some(&[0, 1, 0, 0][..]),
            "{}",
            font.name
        );
    }
}

#[test]
fn egui_draws_text_headings_and_code_with_the_bundled_fonts() {
    let fonts = BundledFonts::new(bundle_folder()).load().unwrap();
    // egui's own fonts have no arrows; Inter and JetBrains Mono have them.
    assert!(fonts_with(&[], FontFamily::Proportional, '←').is_empty());
    assert!(fonts_with(&fonts, FontFamily::Proportional, '←').contains(&"inter".to_owned()));
    assert!(fonts_with(&fonts, FontFamily::Monospace, '→').contains(&"jetbrains-mono".to_owned()));
    // Headings have the same strong letters as words that stand out, before all others.
    for family in [HEADING_FAMILY, STRONG_FAMILY] {
        let name = FontFamily::Name(family.into());
        assert!(fonts_with(&fonts, name.clone(), 'Ä').contains(&"inter-semibold".to_owned()));
        let definitions = font_definitions(&fonts);
        let first = definitions.families.get(&name).and_then(|all| all.first());
        assert_eq!(
            first.map(String::as_str),
            Some("inter-semibold"),
            "{family}"
        );
    }
}

/// Says on the error output, past the capture of the test harness, what this run did not
/// check.
fn not_checked(what: &str) {
    use std::io::Write as _;
    let _ = writeln!(std::io::stderr(), "NOT CHECKED: {what}");
}
