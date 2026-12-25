//! Reading token files: what is accepted, and each way a file is refused.

use easylabs_theme::{
    DesignTokens, FontSource, MAX_TOKEN_BYTES, Role, TOKENS_SCHEMA_VERSION, ThemeError, ThemeKind,
    TokenFault,
};
use std::path::Path;

mod common;
use common::{BUILTIN_TEXT, insert, remove, set};

fn refused(text: &str) -> ThemeError {
    match DesignTokens::from_toml(text) {
        Ok(_) => panic!("the file has to be refused"),
        Err(error) => error,
    }
}

fn format_detail(text: &str) -> String {
    match refused(text) {
        ThemeError::Format { detail } => detail,
        other => panic!("expected a format error, got {other:?}"),
    }
}

#[test]
fn the_built_in_set_loads_and_passes_every_check() {
    let tokens = DesignTokens::builtin().unwrap();
    assert_eq!(tokens.schema_version, TOKENS_SCHEMA_VERSION);
    assert_eq!(tokens.validate(), Vec::<TokenFault>::new());
    assert_eq!(DesignTokens::from_toml(BUILTIN_TEXT).unwrap(), tokens);
}

#[test]
fn the_built_in_set_has_three_distinct_themes() {
    let tokens = DesignTokens::builtin().unwrap();
    let [dark, light, contrast] = ThemeKind::ALL.map(|kind| tokens.palette(kind));
    assert!(std::ptr::eq(dark, &tokens.palettes.dark));
    assert!(std::ptr::eq(light, &tokens.palettes.light));
    assert!(std::ptr::eq(contrast, &tokens.palettes.high_contrast));
    assert_ne!(dark.pane_bg, light.pane_bg);
    assert_ne!(dark.pane_bg, contrast.header_bg);
    assert!(
        light.pane_bg.r > 200 && dark.pane_bg.r < 60,
        "light is light, dark is dark"
    );
}

#[test]
fn every_palette_has_eight_distinct_plot_series() {
    let tokens = DesignTokens::builtin().unwrap();
    for kind in ThemeKind::ALL {
        let series = &tokens.palette(kind).plot_series;
        assert!(series.len() >= 8, "{kind}");
        let mut seen = series.clone();
        seen.sort_by_key(|colour| (colour.r, colour.g, colour.b, colour.a));
        seen.dedup();
        assert_eq!(seen.len(), series.len(), "{kind} repeats a colour");
    }
}

#[test]
fn the_built_in_set_names_font_files_only_if_they_exist_with_a_licence() {
    let tokens = DesignTokens::builtin().unwrap();
    let families = &tokens.typography.families;
    for source in families.proportional.iter().chain(&families.monospace) {
        if let FontSource::File { path, license } = source {
            let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
            assert!(file.is_file(), "{path} is not in the crate");
            assert!(!license.trim().is_empty());
        }
    }
}

#[test]
fn a_font_file_with_a_licence_is_read() {
    let text = set(
        BUILTIN_TEXT,
        "typography.families",
        "monospace",
        r#"[{ source = "file", path = "fonts/mono.ttf", license = "OFL-1.1" }, { source = "builtin" }]"#,
    );
    let tokens = DesignTokens::from_toml(&text).unwrap();
    assert_eq!(
        tokens.typography.families.monospace,
        [
            FontSource::File {
                path: "fonts/mono.ttf".to_owned(),
                license: "OFL-1.1".to_owned()
            },
            FontSource::Builtin
        ]
    );
}

#[test]
fn a_font_file_without_a_licence_is_refused() {
    let blank = set(
        BUILTIN_TEXT,
        "typography.families",
        "monospace",
        r#"[{ source = "file", path = "fonts/mono.ttf", license = "" }]"#,
    );
    let ThemeError::Invalid { faults } = refused(&blank) else {
        panic!("expected the rule check to refuse the file");
    };
    assert_eq!(
        faults,
        [TokenFault::FontWithoutLicense {
            family: "monospace",
            index: 0
        }]
    );
    let missing = set(
        BUILTIN_TEXT,
        "typography.families",
        "monospace",
        r#"[{ source = "file", path = "fonts/mono.ttf" }]"#,
    );
    assert!(format_detail(&missing).contains("license"));
}

#[test]
fn a_font_source_has_to_be_a_known_kind_without_extra_fields() {
    for source in [
        r#"{ source = "web", path = "x" }"#,
        r#"{ source = "builtin", path = "x" }"#,
        r#"{ path = "x" }"#,
    ] {
        let text = set(
            BUILTIN_TEXT,
            "typography.families",
            "monospace",
            &format!("[{source}]"),
        );
        assert_eq!(refused(&text).code(), "EL-THEME-001", "{source}");
    }
}

#[test]
fn text_that_is_too_weak_is_refused_with_every_fault_listed() {
    let text = set(BUILTIN_TEXT, "palettes.light", "text_muted", "\"#777777\"");
    let text = set(&text, "palettes.dark", "wire", "\"#14161B\"");
    let error = refused(&text);
    assert_eq!(error.code(), "EL-THEME-004");
    let ThemeError::Invalid { faults } = error else {
        panic!("expected the rule check to refuse the file");
    };
    assert!(faults.iter().any(|fault| matches!(
        fault,
        TokenFault::Contrast {
            theme: ThemeKind::Light,
            fg: Role::TextMuted,
            bg: Role::PaneBg,
            ..
        }
    )));
    assert!(faults.iter().any(|fault| matches!(
        fault,
        TokenFault::Contrast {
            theme: ThemeKind::Dark,
            fg: Role::Wire,
            bg: Role::CanvasBg,
            ..
        }
    )));
}

#[test]
fn the_error_of_a_refused_file_says_how_many_rules_failed() {
    let text = set(BUILTIN_TEXT, "palettes.light", "text", "\"#FFFFFF\"");
    let message = refused(&text).to_string();
    assert!(message.contains("rule"), "{message}");
    assert!(message.contains("light"), "{message}");
}

#[test]
fn a_missing_role_is_refused_and_named() {
    let text = remove(BUILTIN_TEXT, "palettes.dark", "inset_bg");
    let detail = format_detail(&text);
    assert!(detail.contains("inset_bg"), "{detail}");
}

#[test]
fn a_missing_palette_section_is_refused() {
    let text = BUILTIN_TEXT.replace("[palettes.high_contrast]", "[palettes.contrast]");
    assert_eq!(refused(&text).code(), "EL-THEME-001");
}

#[test]
fn a_missing_size_is_refused() {
    let text = remove(BUILTIN_TEXT, "sizing", "min_interactive");
    assert!(format_detail(&text).contains("min_interactive"));
    let text = remove(BUILTIN_TEXT, "motion", "animation_seconds");
    assert!(format_detail(&text).contains("animation_seconds"));
}

#[test]
fn an_unknown_field_is_refused_in_every_section() {
    for section in [
        "palettes.dark",
        "spacing",
        "radius",
        "stroke",
        "typography.body",
        "typography.families",
        "sizing",
        "motion",
    ] {
        let text = insert(BUILTIN_TEXT, section, "sparkle = 1");
        let detail = format_detail(&text);
        assert!(detail.contains("sparkle"), "[{section}] {detail}");
        assert!(detail.contains("(line "), "the place is missing: {detail}");
    }
    let text = format!("sparkle = 1\n{BUILTIN_TEXT}");
    assert!(format_detail(&text).contains("sparkle"));
    let text = format!("{BUILTIN_TEXT}\n[typography.sparkle]\nsize = 1.0\nline_height = 1.0\n");
    assert!(format_detail(&text).contains("sparkle"));
}

#[test]
fn a_field_of_the_wrong_kind_is_refused() {
    let text = set(BUILTIN_TEXT, "spacing", "m", "\"wide\"");
    assert_eq!(refused(&text).code(), "EL-THEME-001");
    let text = set(BUILTIN_TEXT, "palettes.dark", "text", "12");
    assert_eq!(refused(&text).code(), "EL-THEME-001");
}

#[test]
fn a_colour_that_is_not_one_is_refused_and_shown() {
    let text = set(BUILTIN_TEXT, "palettes.dark", "text", "\"#12345\"");
    let detail = format_detail(&text);
    assert!(detail.contains("#12345"), "{detail}");
    let text = set(
        BUILTIN_TEXT,
        "palettes.dark",
        "plot_series",
        r##"["#56C4B2", "blue"]"##,
    );
    assert!(format_detail(&text).contains("blue"));
}

#[test]
fn too_few_plot_series_are_refused() {
    let text = set(
        BUILTIN_TEXT,
        "palettes.dark",
        "plot_series",
        r##"["#56C4B2", "#F0A07E", "#9DB0FF", "#D2C47A", "#C3A6F0", "#86C98F", "#FF8FB1"]"##,
    );
    let ThemeError::Invalid { faults } = refused(&text) else {
        panic!("expected the rule check to refuse the file");
    };
    assert_eq!(
        faults,
        [TokenFault::TooFewPlotSeries {
            theme: ThemeKind::Dark,
            found: 7,
            min: 8
        }]
    );
}

#[test]
fn sizes_below_the_floor_are_refused() {
    let text = set(BUILTIN_TEXT, "sizing", "min_interactive", "20.0");
    assert!(matches!(
        refused(&text),
        ThemeError::Invalid { faults } if faults == [TokenFault::InteractiveTooSmall { found: 20.0, min: 24.0 }]
    ));
    let text = set(BUILTIN_TEXT, "typography.body", "size", "11.0");
    assert!(matches!(
        refused(&text),
        ThemeError::Invalid { faults } if faults == [TokenFault::BodyTooSmall { found: 11.0, min: 12.0 }]
    ));
}

#[test]
fn numbers_that_are_not_finite_are_refused() {
    for bad in ["nan", "inf", "-inf"] {
        let text = set(BUILTIN_TEXT, "spacing", "m", bad);
        let ThemeError::Invalid { faults } = refused(&text) else {
            panic!("{bad}: expected the rule check to refuse the file");
        };
        assert!(
            faults.iter().any(|fault| matches!(
                fault,
                TokenFault::BadNumber {
                    field: "spacing.m",
                    ..
                }
            )),
            "{bad}: {faults:?}"
        );
    }
}

#[test]
fn a_whole_number_is_accepted_where_a_size_is_expected() {
    let text = set(BUILTIN_TEXT, "spacing", "m", "12");
    assert_eq!(DesignTokens::from_toml(&text).unwrap().spacing.m, 12.0);
}

#[test]
fn a_file_of_a_newer_version_is_refused_before_its_content_is_read() {
    let text = BUILTIN_TEXT.replace("schema_version = 1", "schema_version = 2");
    let text = insert(&text, "spacing", "gap_of_the_future = 3.0");
    let error = refused(&text);
    assert_eq!(
        error,
        ThemeError::UnsupportedSchemaVersion {
            found: 2,
            supported: TOKENS_SCHEMA_VERSION
        }
    );
    assert_eq!(error.code(), "EL-THEME-005");
}

#[test]
fn the_schema_version_is_required_and_has_to_be_a_number() {
    let text = BUILTIN_TEXT.replace("schema_version = 1\n", "");
    assert!(format_detail(&text).contains("schema_version"));
    let text = BUILTIN_TEXT.replace("schema_version = 1", "schema_version = \"1\"");
    assert_eq!(refused(&text).code(), "EL-THEME-001");
    let text = BUILTIN_TEXT.replace("schema_version = 1", "schema_version = 0");
    assert!(matches!(
        refused(&text),
        ThemeError::UnsupportedSchemaVersion { found: 0, .. }
    ));
}

#[test]
fn a_key_that_appears_twice_is_refused() {
    let text = insert(BUILTIN_TEXT, "spacing", "m = 99.0");
    assert_eq!(refused(&text).code(), "EL-THEME-001");
}

#[test]
fn text_that_is_not_toml_is_refused() {
    for text in [
        "",
        "this is not toml",
        "[palettes",
        "schema_version = 1\n[[[",
        "\u{0}",
    ] {
        assert_eq!(refused(text).code(), "EL-THEME-001", "{text:?}");
    }
}

#[test]
fn an_oversized_input_is_refused() {
    let text = format!("{BUILTIN_TEXT}\n# {}", "x".repeat(MAX_TOKEN_BYTES));
    let detail = format_detail(&text);
    assert!(detail.contains(&MAX_TOKEN_BYTES.to_string()), "{detail}");
    assert!(
        BUILTIN_TEXT.len() < MAX_TOKEN_BYTES / 4,
        "the real file is far below the limit"
    );
}

/// The names in the tables multiply: a kilobyte gives more levels than the stack holds.
#[test]
fn a_text_nested_too_deeply_is_refused_before_it_is_read() {
    let name = vec!["a"; 20].join(".");
    let text = format!(
        "schema_version = 1\nz = {}1{}",
        format!("{{{name} = ").repeat(70),
        "}".repeat(70)
    );
    assert!(format_detail(&text).contains("line 2"));
}
