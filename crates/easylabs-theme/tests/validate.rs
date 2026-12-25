//! `DesignTokens::validate` on the built-in values and on values that break one rule each.

use easylabs_theme::{Rgba8, Role, ThemeKind, TokenFault};

mod common;

fn colour(text: &str) -> Rgba8 {
    Rgba8::parse(text).unwrap()
}

fn contrast_fault(
    faults: &[TokenFault],
    theme: ThemeKind,
    fg: Role,
    bg: Role,
) -> Option<&TokenFault> {
    faults.iter().find(|fault| {
        matches!(fault, TokenFault::Contrast { theme: t, fg: f, bg: b, .. }
            if *t == theme && *f == fg && *b == bg)
    })
}

#[test]
fn the_built_in_values_break_no_rule() {
    assert_eq!(common::builtin().validate(), Vec::<TokenFault>::new());
}

#[test]
fn text_just_below_4_5_to_1_is_a_fault_and_just_above_is_not() {
    let mut tokens = common::builtin();
    // The ground these two greys are known on is white, as a card of the light theme is.
    assert_eq!(tokens.palettes.light.raised_bg, colour("#FFFFFF"));
    tokens.palettes.light.text_muted = colour("#777777");
    let faults = tokens.validate();
    let fault = contrast_fault(&faults, ThemeKind::Light, Role::TextMuted, Role::RaisedBg)
        .expect("#777777 on white is 4.48:1 and has to fail");
    let TokenFault::Contrast { ratio, min, .. } = fault else {
        unreachable!()
    };
    assert!((*ratio - 4.48).abs() < 0.01);
    assert_eq!(*min, 4.5);

    tokens.palettes.light.text_muted = colour("#767676");
    let faults = tokens.validate();
    assert!(contrast_fault(&faults, ThemeKind::Light, Role::TextMuted, Role::RaisedBg).is_none());
}

#[test]
fn high_contrast_asks_for_7_to_1() {
    let mut tokens = common::builtin();
    tokens.palettes.high_contrast = tokens.palettes.dark.clone();
    let faults = tokens.validate();
    assert!(!faults.is_empty());
    for fault in &faults {
        let TokenFault::Contrast { theme, min, .. } = fault else {
            panic!("unexpected fault {fault}");
        };
        assert_eq!(*theme, ThemeKind::HighContrast);
        assert!(*min == 7.0 || *min == 4.5, "{fault}");
    }
    let muted = contrast_fault(
        &faults,
        ThemeKind::HighContrast,
        Role::TextMuted,
        Role::RaisedBg,
    )
    .expect("the dark muted text is below 7:1 on a raised surface");
    assert!(matches!(muted, TokenFault::Contrast { min, .. } if *min == 7.0));
}

#[test]
fn text_on_the_accent_colour_is_checked() {
    let mut tokens = common::builtin();
    tokens.palettes.dark.text_on_accent = tokens.palettes.dark.accent;
    let faults = tokens.validate();
    assert!(contrast_fault(&faults, ThemeKind::Dark, Role::TextOnAccent, Role::Accent).is_some());
}

#[test]
fn graphics_too_close_to_their_ground_are_a_fault() {
    let mut tokens = common::builtin();
    tokens.palettes.light.wire = tokens.palettes.light.canvas_bg;
    tokens.palettes.dark.focus_ring = tokens.palettes.dark.pane_bg;
    let faults = tokens.validate();
    assert!(contrast_fault(&faults, ThemeKind::Light, Role::Wire, Role::CanvasBg).is_some());
    assert!(contrast_fault(&faults, ThemeKind::Dark, Role::FocusRing, Role::PaneBg).is_some());
    assert_eq!(faults.len(), 2);
}

#[test]
fn graphics_in_high_contrast_need_4_5_to_1() {
    let mut tokens = common::builtin();
    // #6A6A6A on black is about 3.9:1: enough for graphics in the other themes, not here.
    tokens.palettes.high_contrast.port_open = colour("#6A6A6A");
    tokens.palettes.dark.port_open = colour("#6A6A6A");
    let faults = tokens.validate();
    assert!(
        contrast_fault(
            &faults,
            ThemeKind::HighContrast,
            Role::PortOpen,
            Role::CanvasBg
        )
        .is_some()
    );
    assert!(contrast_fault(&faults, ThemeKind::Dark, Role::PortOpen, Role::CanvasBg).is_none());
}

#[test]
fn a_translucent_surface_is_a_fault_of_its_own() {
    let mut tokens = common::builtin();
    tokens.palettes.dark.pane_bg = colour("#191C2280");
    let faults = tokens.validate();
    let found: Vec<_> = faults
        .iter()
        .filter(|fault| matches!(fault, TokenFault::TranslucentBackground { .. }))
        .collect();
    assert_eq!(
        found,
        [&TokenFault::TranslucentBackground {
            theme: ThemeKind::Dark,
            role: Role::PaneBg
        }]
    );
    assert!(
        faults.iter().all(|fault| !matches!(
            fault,
            TokenFault::Contrast {
                bg: Role::PaneBg,
                theme: ThemeKind::Dark,
                ..
            }
        )),
        "a contrast against a surface without a fixed colour is not computed"
    );
}

#[test]
fn a_translucent_foreground_is_judged_over_its_surface() {
    let mut tokens = common::builtin();
    tokens.palettes.dark.text = colour("#FFFFFF10");
    let faults = tokens.validate();
    assert!(contrast_fault(&faults, ThemeKind::Dark, Role::Text, Role::PaneBg).is_some());
}

#[test]
fn eight_plot_series_are_required() {
    let mut tokens = common::builtin();
    tokens.palettes.dark.plot_series.pop();
    assert_eq!(
        tokens.validate(),
        [TokenFault::TooFewPlotSeries {
            theme: ThemeKind::Dark,
            found: 7,
            min: 8
        }]
    );
    tokens.palettes.dark.plot_series.clear();
    assert_eq!(tokens.validate().len(), 1);
}

#[test]
fn more_than_eight_plot_series_are_fine() {
    let mut tokens = common::builtin();
    tokens.palettes.light.plot_series.push(colour("#000000"));
    assert!(tokens.validate().is_empty());
}

#[test]
fn every_plot_series_needs_3_to_1_on_the_pane() {
    let mut tokens = common::builtin();
    tokens.palettes.dark.plot_series[3] = tokens.palettes.dark.pane_bg;
    let faults = tokens.validate();
    assert_eq!(faults.len(), 1);
    assert!(matches!(
        faults[0],
        TokenFault::PlotSeriesContrast { theme: ThemeKind::Dark, index: 3, min, .. } if min == 3.0
    ));
}
