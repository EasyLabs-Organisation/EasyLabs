//! Colour text and the WCAG contrast formula.

use easylabs_theme::{Rgba8, ThemeError, contrast_ratio};

fn ratio(a: &str, b: &str) -> f32 {
    contrast_ratio(Rgba8::parse(a).unwrap(), Rgba8::parse(b).unwrap())
}

fn assert_close(found: f32, expected: f32, tolerance: f32) {
    assert!(
        (found - expected).abs() <= tolerance,
        "found {found}, expected {expected} (+/- {tolerance})"
    );
}

#[test]
fn black_on_white_is_21_to_1() {
    assert_close(ratio("#000000", "#FFFFFF"), 21.0, 1e-4);
}

#[test]
fn the_same_colour_is_1_to_1() {
    assert_eq!(ratio("#336699", "#336699"), 1.0);
    assert_eq!(ratio("#FFFFFF", "#FFFFFF"), 1.0);
}

#[test]
fn the_order_of_two_opaque_colours_does_not_matter() {
    assert_eq!(ratio("#112233", "#EEDDCC"), ratio("#EEDDCC", "#112233"));
}

#[test]
fn known_pairs_match_published_values() {
    // The grey #767676 is the lightest grey that passes 4.5:1 on white; #777777 just fails.
    assert_close(ratio("#767676", "#FFFFFF"), 4.54, 0.005);
    assert_close(ratio("#777777", "#FFFFFF"), 4.48, 0.005);
    assert_close(ratio("#FFFF00", "#000000"), 19.556, 0.01);
    assert_close(ratio("#0000FF", "#FFFFFF"), 8.592, 0.01);
}

#[test]
fn a_translucent_foreground_is_composited_over_the_background() {
    assert_eq!(ratio("#FFFFFF00", "#000000"), 1.0);
    assert_close(ratio("#000000FF", "#FFFFFF"), 21.0, 1e-4);
    // Black at 128/255 over white is the grey 127, which is 4.0:1 against white.
    assert_close(ratio("#00000080", "#FFFFFF"), 4.0, 0.05);
}

#[test]
fn colours_parse_from_six_or_eight_hex_digits() {
    assert_eq!(Rgba8::parse("#0F1115").unwrap(), Rgba8::rgb(15, 17, 21));
    assert_eq!(Rgba8::parse("#abcdef").unwrap(), Rgba8::rgb(171, 205, 239));
    assert_eq!(
        Rgba8::parse("#56C4B240").unwrap(),
        Rgba8::rgba(86, 196, 178, 64)
    );
    assert!(Rgba8::parse("#000000").unwrap().is_opaque());
    assert!(!Rgba8::parse("#000000FE").unwrap().is_opaque());
}

#[test]
fn colours_print_in_the_form_they_parse_from() {
    assert_eq!(Rgba8::rgb(15, 17, 21).to_string(), "#0F1115");
    assert_eq!(Rgba8::rgba(86, 196, 178, 64).to_string(), "#56C4B240");
    for text in ["#0F1115", "#56C4B240", "#FFFFFF"] {
        assert_eq!(Rgba8::parse(text).unwrap().to_string(), text);
    }
}

#[test]
fn malformed_colours_are_refused_with_code_002() {
    for text in [
        "",
        "#",
        "000000",
        "#00000",
        "#0000000",
        "#000000000",
        "#GG0000",
        "#12345 ",
        " #123456",
        "#ÄÄÄÄÄÄ",
        "#ÄÄÄÄ",
        "#ÄÄÄ",
        "#00000é",
        "#+00000",
        "#-00000",
        "red",
        "#fff",
    ] {
        let error = Rgba8::parse(text).unwrap_err();
        assert!(matches!(error, ThemeError::Colour { .. }), "{text:?}");
        assert_eq!(error.code(), "EL-THEME-002");
    }
}

#[test]
fn a_long_refused_colour_is_shortened_in_the_error() {
    let error = Rgba8::parse(&"x".repeat(10_000)).unwrap_err();
    assert!(error.to_string().len() < 200);
}
