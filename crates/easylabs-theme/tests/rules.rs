//! The table of contrast rules and the vocabulary it is written in.

use easylabs_theme::{CONTRAST_RULES, ContrastRule, Role, ThemeKind};
use std::collections::BTreeSet;

mod common;

fn rule(fg: Role, bg: Role) -> Option<&'static ContrastRule> {
    CONTRAST_RULES
        .iter()
        .find(|rule| rule.fg == fg && rule.bg == bg)
}

#[test]
fn text_has_to_hold_4_5_to_1_on_every_surface_it_stands_on() {
    let surfaces = [
        Role::WindowBg,
        Role::PaneBg,
        Role::HeaderBg,
        Role::InsetBg,
        Role::RaisedBg,
        Role::NodeBg,
        Role::NodeHeaderBg,
    ];
    for fg in [Role::Text, Role::TextMuted] {
        for bg in surfaces {
            let rule = rule(fg, bg).unwrap_or_else(|| panic!("no rule for {fg} on {bg}"));
            assert_eq!(
                (rule.min, rule.min_high_contrast),
                (4.5, 7.0),
                "{fg} on {bg}"
            );
        }
    }
    let on_accent = rule(Role::TextOnAccent, Role::Accent).unwrap();
    assert_eq!((on_accent.min, on_accent.min_high_contrast), (4.5, 7.0));
}

#[test]
fn graphics_have_to_hold_3_to_1_on_their_ground() {
    for fg in [
        Role::Wire,
        Role::WireInvalid,
        Role::PortWired,
        Role::PortBatch,
        Role::PortOpen,
        Role::NodeSelected,
    ] {
        let rule = rule(fg, Role::CanvasBg).unwrap_or_else(|| panic!("no rule for {fg}"));
        assert_eq!((rule.min, rule.min_high_contrast), (3.0, 4.5), "{fg}");
    }
    for fg in [Role::BorderStrong, Role::FocusRing] {
        let rule = rule(fg, Role::PaneBg).unwrap_or_else(|| panic!("no rule for {fg}"));
        assert_eq!((rule.min, rule.min_high_contrast), (3.0, 4.5), "{fg}");
    }
}

#[test]
fn the_table_holds_exactly_those_rules() {
    // 2 text roles x 7 surfaces, text on accent, 6 graph roles, 2 interface roles.
    assert_eq!(CONTRAST_RULES.len(), 14 + 1 + 6 + 2);
    let pairs: BTreeSet<_> = CONTRAST_RULES.iter().map(|r| (r.fg, r.bg)).collect();
    assert_eq!(pairs.len(), CONTRAST_RULES.len(), "a pair is listed twice");
}

#[test]
fn high_contrast_never_asks_for_less_than_the_other_themes() {
    for rule in CONTRAST_RULES {
        assert!(rule.min >= 3.0, "{} on {}", rule.fg, rule.bg);
        assert!(
            rule.min_high_contrast > rule.min,
            "{} on {}",
            rule.fg,
            rule.bg
        );
        assert_ne!(rule.fg, rule.bg);
    }
}

#[test]
fn the_minimum_depends_on_the_theme() {
    let rule = rule(Role::Text, Role::PaneBg).unwrap();
    assert_eq!(rule.minimum(ThemeKind::Dark), 4.5);
    assert_eq!(rule.minimum(ThemeKind::Light), 4.5);
    assert_eq!(rule.minimum(ThemeKind::HighContrast), 7.0);
}

#[test]
fn every_role_has_a_unique_name_that_is_a_key_of_the_token_file() {
    assert_eq!(Role::ALL.len(), 32);
    let names: BTreeSet<_> = Role::ALL.iter().map(|role| role.name()).collect();
    assert_eq!(names.len(), Role::ALL.len());
    for role in Role::ALL {
        let key = format!("\n{} = ", role.name());
        assert!(common::BUILTIN_TEXT.contains(&key), "{role}");
        assert_eq!(role.to_string(), role.name());
    }
}

#[test]
fn every_role_reads_its_own_field_of_a_palette() {
    let tokens = common::builtin();
    let palette = tokens.palette(ThemeKind::Dark);
    assert_eq!(palette.color(Role::WindowBg), palette.window_bg);
    assert_eq!(palette.color(Role::TextOnAccent), palette.text_on_accent);
    assert_eq!(palette.color(Role::PortOpen), palette.port_open);
    let distinct: BTreeSet<_> = Role::ALL
        .iter()
        .map(|role| palette.color(*role).to_string())
        .collect();
    assert!(distinct.len() > 20, "roles read the same field");
}

#[test]
fn themes_have_stable_names() {
    assert_eq!(ThemeKind::ALL.len(), 3);
    let names: Vec<_> = ThemeKind::ALL.iter().map(ToString::to_string).collect();
    assert_eq!(names, ["dark", "light", "high_contrast"]);
}
