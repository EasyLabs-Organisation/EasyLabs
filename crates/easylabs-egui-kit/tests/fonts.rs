//! The fonts of the design values.

use easylabs_egui_kit::install_fonts;
use easylabs_theme::{DesignTokens, FontSource};

fn builtin() -> DesignTokens {
    DesignTokens::builtin().unwrap_or_else(|error| panic!("built-in tokens: {error}"))
}

#[test]
fn builtin_fonts_install() {
    let ctx = egui::Context::default();
    assert!(install_fonts(&ctx, &builtin().typography).is_ok());
}

#[test]
fn a_font_file_is_reported_and_the_builtin_font_stays() {
    let mut typography = builtin().typography;
    typography.families.monospace.insert(
        0,
        FontSource::File {
            path: "fonts/mono.ttf".to_owned(),
            license: "OFL-1.1".to_owned(),
        },
    );
    let ctx = egui::Context::default();
    let error = install_fonts(&ctx, &typography)
        .err()
        .unwrap_or_else(|| panic!("a font file that the kit cannot read was accepted"));
    assert_eq!(error.code(), "EL-KIT-002");
    assert!(error.to_string().contains("fonts/mono.ttf"), "{error}");

    // Text still draws with the built-in font.
    let mut galley_width = 0.0;
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        galley_width = ui
            .label(egui::RichText::new("abc").monospace())
            .rect
            .width();
    });
    // Without a window nobody uploads the textures of the frame; egui wants that said.
    output.textures_delta.clear();
    assert!(galley_width > 0.0);
}
