//! Every pair of colours the interface draws one on the other holds its contrast in every
//! shipped theme: text 4.5 to 1, lines and marks with meaning 3 to 1, and 7 and 4.5 to 1 in
//! the high contrast theme.
//!
//! The test prints the whole table (`cargo test -- --nocapture`), so that the numbers can be
//! compared before and after a change of colour.

use easylabs_theme::{DesignTokens, Ink, Role, ThemeKind, drawn_contrasts, drawn_pairs};

fn name(pair: &easylabs_theme::DrawnPair) -> String {
    match pair.over {
        Some(under) => format!("{} on {} over {}", pair.fg, pair.bg, under),
        None => format!("{} on {}", pair.fg, pair.bg),
    }
}

#[test]
fn every_drawn_pair_holds_its_contrast_in_every_theme() {
    let tokens = DesignTokens::builtin().expect("the shipped design loads");
    let mut broken = Vec::new();
    for theme in ThemeKind::ALL {
        for worked in drawn_contrasts(theme, tokens.palette(theme)) {
            let mark = if worked.holds() { "" } else { "  <-- too low" };
            println!(
                "{theme:?}\t{}\t{:.2}\t{:.1}{mark}",
                name(&worked.pair),
                worked.ratio,
                worked.min
            );
            if !worked.holds() {
                broken.push(format!(
                    "{theme:?}: {} is {:.2}, needs {:.1}",
                    name(&worked.pair),
                    worked.ratio,
                    worked.min
                ));
            }
        }
    }
    assert!(
        broken.is_empty(),
        "{} pairs too low:\n{}",
        broken.len(),
        broken.join("\n")
    );
}

#[test]
fn the_list_covers_text_on_every_surface_and_every_mark_on_the_canvas() {
    let pairs = drawn_pairs();
    let has = |fg: Role, bg: Role, ink: Ink| {
        pairs
            .iter()
            .any(|pair| pair.fg == fg && pair.bg == bg && pair.ink == ink)
    };
    for bg in [
        Role::WindowBg,
        Role::PaneBg,
        Role::HeaderBg,
        Role::InsetBg,
        Role::RaisedBg,
        Role::HoverBg,
        Role::AccentMuted,
        Role::NodeBg,
        Role::NodeHeaderBg,
        Role::CanvasBg,
        Role::SelectionBg,
    ] {
        for fg in [
            Role::Text,
            Role::TextMuted,
            Role::Accent,
            Role::Success,
            Role::Warning,
            Role::Danger,
            Role::Info,
        ] {
            assert!(has(fg, bg, Ink::Text), "{fg} on {bg}");
        }
    }
    for fg in [
        Role::NodeBorder,
        Role::NodeSelected,
        Role::Wire,
        Role::WireSelected,
        Role::WireInvalid,
        Role::PortWired,
        Role::PortBatch,
        Role::PortOpen,
    ] {
        assert!(has(fg, Role::CanvasBg, Ink::Graphic), "{fg}");
    }
    assert!(has(Role::Accent, Role::InsetBg, Ink::Graphic), "progress");
    assert!(has(Role::TextOnAccent, Role::Accent, Ink::Text));
    // Text that cannot be used is exempt, and never listed as information.
    assert!(!pairs.iter().any(|pair| pair.fg == Role::TextDisabled));
}
