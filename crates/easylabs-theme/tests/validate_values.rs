//! `DesignTokens::validate` on sizes, fonts and lengths, and the codes of every kind of fault.

use easylabs_theme::{DesignTokens, FontSource, Role, ThemeKind, TokenFault};

mod common;

#[test]
fn interactive_targets_are_at_least_24_px() {
    let mut tokens = common::builtin();
    tokens.sizing.min_interactive = 24.0;
    assert!(tokens.validate().is_empty());
    tokens.sizing.min_interactive = 23.9;
    assert_eq!(
        tokens.validate(),
        [TokenFault::InteractiveTooSmall {
            found: 23.9,
            min: 24.0
        }]
    );
}

#[test]
fn body_text_is_at_least_12_px() {
    let mut tokens = common::builtin();
    tokens.typography.body.size = 12.0;
    assert!(tokens.validate().is_empty());
    tokens.typography.body.size = 11.9;
    assert_eq!(
        tokens.validate(),
        [TokenFault::BodyTooSmall {
            found: 11.9,
            min: 12.0
        }]
    );
}

fn file(path: &str, license: &str) -> FontSource {
    FontSource::File {
        path: path.to_owned(),
        license: license.to_owned(),
    }
}

#[test]
fn a_font_file_needs_a_licence() {
    let mut tokens = common::builtin();
    tokens.typography.families.proportional =
        vec![file("fonts/a.ttf", "OFL-1.1"), FontSource::Builtin];
    assert!(tokens.validate().is_empty());
    for blank in ["", "   ", "\t"] {
        tokens.typography.families.proportional =
            vec![FontSource::Builtin, file("fonts/a.ttf", blank)];
        assert_eq!(
            tokens.validate(),
            [TokenFault::FontWithoutLicense {
                family: "proportional",
                index: 1
            }],
            "{blank:?}"
        );
    }
    tokens.typography.families.proportional = vec![FontSource::Builtin];
    tokens.typography.families.monospace = vec![file("m.ttf", "")];
    assert_eq!(
        tokens.validate(),
        [TokenFault::FontWithoutLicense {
            family: "monospace",
            index: 0
        }]
    );
}

#[test]
fn a_font_path_stays_inside_the_crate() {
    for path in [
        "",
        "../a.ttf",
        "fonts/../../a.ttf",
        "/a.ttf",
        "\\a.ttf",
        "C:/a.ttf",
        "C:\\a.ttf",
        "fonts\\..\\a.ttf",
    ] {
        let mut tokens = common::builtin();
        tokens.typography.families.monospace = vec![file(path, "OFL-1.1")];
        assert_eq!(
            tokens.validate(),
            [TokenFault::FontPathUnsafe {
                family: "monospace",
                index: 0
            }],
            "{path:?}"
        );
    }
}

#[test]
fn a_family_without_any_font_is_a_fault() {
    let mut tokens = common::builtin();
    tokens.typography.families.proportional.clear();
    assert_eq!(
        tokens.validate(),
        [TokenFault::EmptyFontFamily {
            family: "proportional"
        }]
    );
}

#[test]
fn sizes_have_to_be_finite_and_positive() {
    type Setter = fn(&mut DesignTokens, f32);
    let cases: [(&str, Setter); 6] = [
        ("spacing.m", |t, v| t.spacing.m = v),
        ("radius.l", |t, v| t.radius.l = v),
        ("stroke.focus", |t, v| t.stroke.focus = v),
        ("typography.heading.line_height", |t, v| {
            t.typography.heading.line_height = v
        }),
        ("sizing.port_hit_radius", |t, v| {
            t.sizing.port_hit_radius = v
        }),
        ("motion.animation_seconds", |t, v| {
            t.motion.animation_seconds = v
        }),
    ];
    for (field, set) in cases {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0] {
            let mut tokens = common::builtin();
            set(&mut tokens, bad);
            let faults = tokens.validate();
            assert!(
                faults.iter().any(
                    |fault| matches!(fault, TokenFault::BadNumber { field: f, .. } if *f == field)
                ),
                "{field} = {bad}: {faults:?}"
            );
        }
    }
}

#[test]
fn zero_is_fine_where_nothing_is_divided_by_it() {
    let mut tokens = common::builtin();
    tokens.spacing.xs = 0.0;
    tokens.radius.s = 0.0;
    tokens.motion.animation_seconds = 0.0;
    assert!(tokens.validate().is_empty());
}

#[test]
fn zero_is_a_fault_where_a_size_must_exist() {
    for set in [
        (|t: &mut DesignTokens| t.stroke.hairline = 0.0) as fn(&mut DesignTokens),
        |t| t.typography.small.size = 0.0,
        |t| t.sizing.grid_step = 0.0,
    ] {
        let mut tokens = common::builtin();
        set(&mut tokens);
        let faults = tokens.validate();
        assert_eq!(faults.len(), 1, "{faults:?}");
        assert!(matches!(faults[0], TokenFault::BadNumber { .. }));
    }
}

#[test]
fn every_kind_of_fault_has_a_stable_code_and_a_message() {
    let faults = [
        TokenFault::Contrast {
            theme: ThemeKind::Dark,
            fg: Role::Text,
            bg: Role::PaneBg,
            ratio: 2.0,
            min: 4.5,
        },
        TokenFault::TranslucentBackground {
            theme: ThemeKind::Light,
            role: Role::PaneBg,
        },
        TokenFault::TooFewPlotSeries {
            theme: ThemeKind::Dark,
            found: 1,
            min: 8,
        },
        TokenFault::PlotSeriesContrast {
            theme: ThemeKind::Dark,
            index: 0,
            ratio: 1.0,
            min: 3.0,
        },
        TokenFault::InteractiveTooSmall {
            found: 10.0,
            min: 24.0,
        },
        TokenFault::BodyTooSmall {
            found: 10.0,
            min: 12.0,
        },
        TokenFault::FontWithoutLicense {
            family: "monospace",
            index: 0,
        },
        TokenFault::FontPathUnsafe {
            family: "monospace",
            index: 0,
        },
        TokenFault::EmptyFontFamily {
            family: "monospace",
        },
        TokenFault::BadNumber {
            field: "spacing.m",
            value: -1.0,
        },
    ];
    let codes: Vec<_> = faults.iter().map(TokenFault::code).collect();
    assert_eq!(
        codes,
        [
            "EL-THEME-101",
            "EL-THEME-102",
            "EL-THEME-103",
            "EL-THEME-104",
            "EL-THEME-105",
            "EL-THEME-106",
            "EL-THEME-107",
            "EL-THEME-108",
            "EL-THEME-109",
            "EL-THEME-110",
        ]
    );
    let first = faults[0].to_string();
    assert!(
        first.contains("dark") && first.contains("text") && first.contains("pane_bg"),
        "{first}"
    );
    assert!(first.contains("2.00") && first.contains("4.50"), "{first}");
    for fault in &faults {
        assert!(!fault.to_string().is_empty());
    }
}
