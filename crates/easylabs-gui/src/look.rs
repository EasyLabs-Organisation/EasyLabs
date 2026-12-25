//! From the settings of the user to the look of the window: the theme of the drawing kit,
//! and the presets Calm, Balanced and Dense of the design.

use easylabs_egui_kit::{CornerRounding, Density as KitDensity, TextSize, ThemeSettings};
use easylabs_workbench::{
    Animation, AppSettings, Appearance, Arrangement, Corners, Density, FlowDirection, GridStyle,
    Navigation, ShapeLabels, WireStyle,
};

/// The theme of the drawing kit for `appearance`. `reduce_motion` turns animation off on
/// top of what the settings say (tests ask for that).
pub fn theme_settings(appearance: &Appearance, reduce_motion: bool) -> ThemeSettings {
    let density = match appearance.density {
        Density::Compact => KitDensity::COMPACT,
        Density::Comfortable => KitDensity::STANDARD,
        Density::Spacious => KitDensity::COMFORTABLE,
    };
    let corners = match appearance.corners {
        Corners::Square => CornerRounding::SQUARE,
        Corners::Small => CornerRounding::new(50).unwrap_or_default(),
        Corners::Medium => CornerRounding::STANDARD,
        Corners::Large => CornerRounding::ROUND,
    };
    // The settings and the kit share one range; a value outside it (from a file written
    // by hand) is moved to its nearest end.
    let text_size = TextSize::new(
        appearance
            .text_size_percent
            .clamp(TextSize::MIN, TextSize::MAX),
    )
    .unwrap_or_default();
    ThemeSettings {
        kind: appearance.theme.kind(),
        scale: appearance.scale(),
        density,
        corners,
        text_size,
        reduce_motion: reduce_motion || appearance.animation != Animation::Full,
    }
}

/// A bundle of settings chosen at once. Each value can be changed afterwards; the theme
/// stays as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Preset {
    /// Much room, large round corners, nothing that only experts need.
    Calm,
    /// The recommendation of the design.
    Balanced,
    /// Much on the screen: the expert arrangement, little room.
    Dense,
}

/// What a preset sets.
struct Bundle {
    density: Density,
    corners: Corners,
    navigation: Navigation,
    arrangement: Arrangement,
    explanations: bool,
    flow: FlowDirection,
    wires: WireStyle,
    grid: GridStyle,
    minimap: bool,
}

impl Preset {
    /// Every preset, from the calmest to the densest.
    pub const ALL: [Preset; 3] = [Self::Calm, Self::Balanced, Self::Dense];

    /// The key of its name in the texts of the window.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Calm => "view.calm",
            Self::Balanced => "view.balanced",
            Self::Dense => "view.dense",
        }
    }

    fn bundle(self) -> Bundle {
        match self {
            Self::Calm => Bundle {
                density: Density::Spacious,
                corners: Corners::Large,
                navigation: Navigation::Rail,
                arrangement: Arrangement::Simple,
                explanations: true,
                flow: FlowDirection::LeftToRight,
                wires: WireStyle::Curved,
                grid: GridStyle::Dots,
                minimap: false,
            },
            Self::Balanced => Bundle {
                density: Density::Comfortable,
                corners: Corners::Medium,
                navigation: Navigation::Rail,
                arrangement: Arrangement::Simple,
                explanations: true,
                flow: FlowDirection::LeftToRight,
                wires: WireStyle::Curved,
                grid: GridStyle::Dots,
                minimap: true,
            },
            Self::Dense => Bundle {
                density: Density::Compact,
                corners: Corners::Small,
                navigation: Navigation::Rail,
                arrangement: Arrangement::Expert,
                explanations: false,
                flow: FlowDirection::TopToBottom,
                wires: WireStyle::Angled,
                grid: GridStyle::Lines,
                minimap: true,
            },
        }
    }

    /// Sets the values of the preset in `settings`.
    pub fn apply(self, settings: &mut AppSettings) {
        let bundle = self.bundle();
        settings.appearance.density = bundle.density;
        settings.appearance.corners = bundle.corners;
        settings.workspace.navigation = bundle.navigation;
        settings.workspace.arrangement = bundle.arrangement;
        settings.workspace.explanations = bundle.explanations;
        settings.canvas.flow = bundle.flow;
        settings.canvas.wires = bundle.wires;
        settings.canvas.grid = bundle.grid;
        settings.canvas.minimap = bundle.minimap;
        settings.canvas.shapes_on_wires = ShapeLabels::Always;
    }

    /// The preset whose values `settings` hold, if any; `None` means own settings.
    pub fn of(settings: &AppSettings) -> Option<Preset> {
        Self::ALL.into_iter().find(|preset| {
            let mut probe = settings.clone();
            preset.apply(&mut probe);
            probe == *settings
        })
    }
}

/// The settings of a person who starts EasyLabs for the first time: the defaults, with the
/// preset the design recommends. Every way back to the defaults leads here too.
pub(crate) fn first_settings() -> AppSettings {
    let mut settings = AppSettings::default();
    Preset::Balanced.apply(&mut settings);
    settings
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_theme::ThemeKind;
    use easylabs_workbench::ThemeChoice;

    #[test]
    fn each_preset_is_recognised_after_it_was_applied_and_keeps_the_theme() {
        for preset in Preset::ALL {
            let mut settings = AppSettings::default();
            settings.appearance.theme = ThemeChoice::Light;
            preset.apply(&mut settings);
            assert_eq!(Preset::of(&settings), Some(preset));
            assert_eq!(settings.appearance.theme, ThemeChoice::Light);
        }
    }

    #[test]
    fn the_areas_stand_in_the_rail_unless_the_person_chooses_the_header() {
        for settings in [AppSettings::default(), first_settings()] {
            assert_eq!(settings.workspace.navigation, Navigation::Rail);
        }
        for preset in Preset::ALL {
            let mut settings = AppSettings::default();
            settings.workspace.navigation = Navigation::TopBar;
            preset.apply(&mut settings);
            assert_eq!(
                settings.workspace.navigation,
                Navigation::Rail,
                "{preset:?}"
            );
        }
    }

    #[test]
    fn one_changed_value_makes_own_settings() {
        let mut settings = AppSettings::default();
        Preset::Balanced.apply(&mut settings);
        settings.appearance.density = Density::Compact;
        assert_eq!(Preset::of(&settings), None);
    }

    #[test]
    fn the_appearance_reaches_the_theme_of_the_kit() {
        let appearance = Appearance {
            theme: ThemeChoice::HighContrast,
            scale_percent: 150,
            density: Density::Compact,
            text_size_percent: 80,
            ..Appearance::default()
        };
        let theme = theme_settings(&appearance, false);
        assert_eq!(theme.kind, ThemeKind::HighContrast);
        assert_eq!(theme.scale.percent(), 150);
        assert_eq!(theme.density, KitDensity::COMPACT);
        assert_eq!(theme.text_size.percent(), TextSize::MIN);
        assert!(!theme.reduce_motion);
        assert!(theme_settings(&appearance, true).reduce_motion);
    }
}
