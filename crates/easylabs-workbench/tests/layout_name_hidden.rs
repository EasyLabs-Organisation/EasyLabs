//! A name a person sees holds no character that is hidden or turns the text around: a
//! layout called "Wide\u{202E}hparg" would show as something else than it is.

use easylabs_workbench::{AppSettings, Area, DockLayout, PaneKind};

#[test]
fn names_with_hidden_or_turning_characters_are_refused() {
    let mut settings = AppSettings::default();
    for name in [
        "Wide\u{202E}hparg",
        "Wide\u{061C}graph",
        "Wide\u{200B}graph",
        "Wide\u{2066}graph",
        "Wide\u{FEFF}graph",
        "Wide\u{2028}graph",
        "Wide\u{E0041}graph",
    ] {
        let error = settings
            .layouts
            .save_custom(name, Area::Design, DockLayout::Pane(PaneKind::Graph))
            .expect_err(name);
        assert!(error.to_string().contains("hidden"), "{name:?}: {error}");
    }
    settings
        .layouts
        .save_custom(
            "Wide graph",
            Area::Design,
            DockLayout::Pane(PaneKind::Graph),
        )
        .unwrap();
}
