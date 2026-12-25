//! A design whose lines are lower than their letters, or whose diagram colours are faint in
//! the high contrast theme, is refused.

use easylabs_theme::{DesignTokens, Rgba8, ThemeKind, TokenFault};

#[test]
fn a_line_lower_than_its_letters_is_a_fault() {
    let mut tokens = DesignTokens::builtin().expect("the shipped design loads");
    tokens.typography.body.size = 16.0;
    tokens.typography.body.line_height = 8.0;
    let faults = tokens.validate();
    assert!(
        faults.contains(&TokenFault::LineTooLow {
            field: "typography.body.line_height",
            size: 16.0,
            line_height: 8.0,
        }),
        "{faults:?}"
    );
    assert_eq!(faults[0].code(), "EL-THEME-111");
}

#[test]
fn a_faint_diagram_colour_is_a_fault_in_the_high_contrast_theme() {
    let mut tokens = DesignTokens::builtin().expect("the shipped design loads");
    // About 3.5 to 1 on black: enough for the other themes, not for high contrast.
    tokens.palettes.high_contrast.plot_series[0] = Rgba8::rgb(0x62, 0x62, 0x62);
    let faults = tokens.validate();
    assert!(
        faults.iter().any(|fault| matches!(
            fault,
            TokenFault::PlotSeriesContrast {
                theme: ThemeKind::HighContrast,
                index: 0,
                min,
                ..
            } if *min == 4.5
        )),
        "{faults:?}"
    );
}

#[test]
fn the_shipped_design_has_no_fault() {
    let tokens = DesignTokens::builtin().expect("the shipped design loads");
    assert_eq!(tokens.validate(), Vec::new());
}
