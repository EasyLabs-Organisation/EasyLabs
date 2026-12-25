//! How the surfaces, the lines and the round corners of the shipped design relate: a card stands
//! out from the ground of its pane, quiet lines stay quieter than the edge of a control, and what
//! is under the pointer looks different from everything around it.

use easylabs_theme::{Rgba8, Role, ThemeKind, contrast_ratio};

mod common;

/// Least contrast between two surfaces that have to be told apart without a line between them.
/// Text and controls need far more; this is only what a quiet surface needs to be seen.
const SURFACE_STEP: f32 = 1.1;

/// The themes that tell surfaces apart by their colour. High contrast does it with white lines.
const SOFT_THEMES: [ThemeKind; 2] = [ThemeKind::Dark, ThemeKind::Light];

#[test]
fn a_card_is_lighter_than_the_ground_of_its_pane() {
    let tokens = common::builtin();
    let black = Rgba8::rgb(0, 0, 0);
    for theme in SOFT_THEMES {
        let palette = tokens.palette(theme);
        let light = |role| contrast_ratio(palette.color(role), black);
        assert!(light(Role::RaisedBg) > light(Role::PaneBg), "{theme}");
        let step = contrast_ratio(palette.raised_bg, palette.pane_bg);
        assert!(step >= SURFACE_STEP, "{theme}: {step}");
    }
}

/// The ground of a resting button is a share of this colour, so it has to differ from everything
/// a button stands on by enough for both steps, at rest and under the pointer.
#[test]
fn a_surface_under_the_pointer_differs_from_every_surface_around_it() {
    let tokens = common::builtin();
    for theme in ThemeKind::ALL {
        let palette = tokens.palette(theme);
        for ground in [
            Role::WindowBg,
            Role::PaneBg,
            Role::HeaderBg,
            Role::RaisedBg,
            Role::InsetBg,
        ] {
            let step = contrast_ratio(palette.hover_bg, palette.color(ground));
            assert!(step >= SURFACE_STEP, "{theme}: {step} on {ground}");
        }
    }
}

#[test]
fn a_quiet_line_is_seen_and_quieter_than_the_edge_of_a_control() {
    let tokens = common::builtin();
    for theme in SOFT_THEMES {
        let palette = tokens.palette(theme);
        for ground in [Role::PaneBg, Role::HeaderBg, Role::RaisedBg] {
            let on_ground = |role| contrast_ratio(palette.color(role), palette.color(ground));
            let (quiet, edge) = (on_ground(Role::Border), on_ground(Role::BorderStrong));
            assert!(quiet >= SURFACE_STEP, "{theme}: {quiet} on {ground}");
            assert!(quiet < edge, "{theme}: {quiet} and {edge} on {ground}");
        }
    }
}

#[test]
fn what_holds_something_is_rounder_than_what_it_holds() {
    let radius = common::builtin().radius;
    assert!(radius.s > 0.0, "the corners of a button are round");
    assert!(radius.s < radius.m, "a card holds buttons");
    assert!(radius.m < radius.l, "a window holds cards");
}

#[test]
fn texts_in_cards_and_in_panes_keep_the_same_room() {
    let spacing = common::builtin().spacing;
    assert_eq!(spacing.m, spacing.pane_padding);
}
