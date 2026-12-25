//! The settings of the view that can be changed at once: in the popup "View" of the
//! header, in the settings window and, one choice at a time, in the command palette.
//!
//! Every control changes the settings in place; the window applies the change in the same
//! frame and saves it in the background. Nothing needs a restart.

use crate::{Preset, UiTexts};
use easylabs_egui_kit::{line_field, page};
use easylabs_i18n::Language;
use easylabs_theme::Scale;
use easylabs_workbench::{AppSettings, Area, Arrangement, Density, Navigation, ThemeChoice};
use egui::{Label, RichText, Ui};

/// The sizes offered, in percent, from the smallest to the largest.
pub const SIZES: [u16; 5] = [75, 100, 125, 150, 200];

/// A step of the size, as the keys for it ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeStep {
    /// To the next larger size offered.
    Larger,
    /// To the next smaller size offered.
    Smaller,
    /// Back to 100 %.
    Standard,
}

impl SizeStep {
    /// The size this step leads to from `percent`, which need not be one of those offered. The
    /// largest and the smallest stay.
    pub fn size_from(self, percent: u16) -> u16 {
        let next = match self {
            Self::Larger => SIZES.into_iter().find(|size| *size > percent),
            Self::Smaller => SIZES.into_iter().rev().find(|size| *size < percent),
            Self::Standard => Some(Scale::default().percent()),
        };
        next.unwrap_or(percent)
    }
}

/// One choice of a setting, as the palette offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingChoice {
    /// A preset of several values.
    Preset(Preset),
    /// A theme.
    Theme(ThemeChoice),
    /// A density.
    Density(Density),
    /// A size in percent.
    Size(u16),
    /// The language of the window.
    Language(Language),
    /// Where the areas are chosen.
    Navigation(Navigation),
    /// The arrangement of the panes.
    Arrangement(Arrangement),
}

const THEMES: [ThemeChoice; 3] = [
    ThemeChoice::Dark,
    ThemeChoice::Light,
    ThemeChoice::HighContrast,
];
const DENSITIES: [Density; 3] = [Density::Compact, Density::Comfortable, Density::Spacious];
const LANGUAGES: [Language; 2] = [Language::En, Language::De];
const NAVIGATIONS: [Navigation; 2] = [Navigation::Rail, Navigation::TopBar];
const ARRANGEMENTS: [Arrangement; 2] = [Arrangement::Simple, Arrangement::Expert];

impl SettingChoice {
    /// Every choice, in the order the palette lists them.
    pub fn all() -> Vec<SettingChoice> {
        let mut all: Vec<SettingChoice> = Preset::ALL.into_iter().map(Self::Preset).collect();
        all.extend(THEMES.map(Self::Theme));
        all.extend(DENSITIES.map(Self::Density));
        all.extend(SIZES.map(Self::Size));
        all.extend(LANGUAGES.map(Self::Language));
        all.extend(NAVIGATIONS.map(Self::Navigation));
        all.extend(ARRANGEMENTS.map(Self::Arrangement));
        all
    }

    /// The key of its text in the palette.
    pub fn key(self) -> String {
        match self {
            Self::Preset(preset) => format!("setting.preset_{}", preset_name(preset)),
            Self::Theme(theme) => format!("setting.theme_{}", theme_name(theme)),
            Self::Density(density) => format!("setting.density_{}", density_name(density)),
            Self::Size(percent) => format!("setting.size_{percent}"),
            Self::Language(language) => format!("setting.language_{}", language_name(language)),
            Self::Navigation(navigation) => {
                format!("setting.navigation_{}", navigation_name(navigation))
            }
            Self::Arrangement(arrangement) => {
                format!("setting.arrangement_{}", arrangement_name(arrangement))
            }
        }
    }

    /// Puts the choice into `settings`.
    pub fn apply(self, settings: &mut AppSettings) {
        match self {
            Self::Preset(preset) => preset.apply(settings),
            Self::Theme(theme) => settings.appearance.theme = theme,
            Self::Density(density) => settings.appearance.density = density,
            Self::Size(percent) => settings.appearance.scale_percent = percent,
            Self::Language(language) => settings.language = Some(language),
            Self::Navigation(navigation) => settings.workspace.navigation = navigation,
            Self::Arrangement(arrangement) => settings.workspace.arrangement = arrangement,
        }
    }
}

fn preset_name(preset: Preset) -> &'static str {
    match preset {
        Preset::Calm => "calm",
        Preset::Balanced => "balanced",
        Preset::Dense => "dense",
    }
}

fn theme_name(theme: ThemeChoice) -> &'static str {
    match theme {
        ThemeChoice::Dark => "dark",
        ThemeChoice::Light => "light",
        ThemeChoice::HighContrast => "high_contrast",
    }
}

fn density_name(density: Density) -> &'static str {
    match density {
        Density::Compact => "compact",
        Density::Comfortable => "comfortable",
        Density::Spacious => "spacious",
    }
}

fn language_name(language: Language) -> &'static str {
    match language {
        Language::En => "en",
        Language::De => "de",
    }
}

fn navigation_name(navigation: Navigation) -> &'static str {
    match navigation {
        Navigation::TopBar => "top_bar",
        Navigation::Rail => "rail",
    }
}

fn arrangement_name(arrangement: Arrangement) -> &'static str {
    match arrangement {
        Arrangement::Simple => "simple",
        Arrangement::Expert => "expert",
    }
}

/// A row of choices under a title; `true` if one was chosen.
pub(crate) fn choice_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    title: &str,
    current: &mut T,
    choices: &[(T, String)],
) -> bool {
    ui.add(Label::new(RichText::new(title).strong()).selectable(false));
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        for (value, text) in choices {
            if ui
                .selectable_label(*current == *value, text.as_str())
                .clicked()
                && *current != *value
            {
                *current = *value;
                changed = true;
            }
        }
    });
    changed
}

/// A hint in plain words below a setting.
pub(crate) fn hint(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).weak()).wrap());
}

/// The presets, and whether the settings follow one; `true` if one was chosen.
pub(crate) fn preset_row(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let mut preset = Preset::of(settings);
    let presets: Vec<(Option<Preset>, String)> = Preset::ALL
        .into_iter()
        .map(|preset| (Some(preset), texts.text(preset.key())))
        .collect();
    let mut changed = false;
    if choice_row(ui, &texts.text("view.preset"), &mut preset, &presets) {
        if let Some(preset) = preset {
            preset.apply(settings);
        }
        changed = true;
    }
    // One line at the same place, so that nothing below moves when no preset fits. Then no
    // preset is chosen, and the line says so in words.
    let line = if Preset::of(settings).is_none() {
        "view.own"
    } else {
        "view.preset_hint"
    };
    hint(ui, &texts.text(line));
    changed
}

/// Dark, light or high contrast.
pub(crate) fn theme_row(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let themes = THEMES.map(|theme| (theme, texts.text(&format!("view.{}", theme_name(theme)))));
    choice_row(
        ui,
        &texts.text("view.theme"),
        &mut settings.appearance.theme,
        &themes,
    )
}

/// How much room there is between things.
pub(crate) fn density_row(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let densities = DENSITIES.map(|density| {
        (
            density,
            texts.text(&format!("view.{}", density_name(density))),
        )
    });
    choice_row(
        ui,
        &texts.text("view.density"),
        &mut settings.appearance.density,
        &densities,
    )
}

/// The size of everything.
pub(crate) fn size_row(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let sizes = SIZES.map(|percent| {
        let value = percent.to_string();
        (
            percent,
            texts.format("view.size_value", &[("percent", value.as_str())]),
        )
    });
    choice_row(
        ui,
        &texts.text("view.size"),
        &mut settings.appearance.scale_percent,
        &sizes,
    )
}

/// The language of the window.
pub(crate) fn language_row(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let mut language = settings.language.unwrap_or(texts.language());
    let languages = LANGUAGES.map(|language| (language, texts.language_name(language)));
    if choice_row(ui, &texts.text("view.language"), &mut language, &languages) {
        settings.language = Some(language);
        return true;
    }
    false
}

/// Where the areas are chosen.
pub(crate) fn navigation_row(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let navigations = NAVIGATIONS.map(|navigation| {
        (
            navigation,
            texts.text(&format!("view.{}", navigation_name(navigation))),
        )
    });
    choice_row(
        ui,
        &texts.text("view.navigation"),
        &mut settings.workspace.navigation,
        &navigations,
    )
}

/// Simple or expert arrangement of the panes, with its hint.
pub(crate) fn arrangement_row(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let arrangements = ARRANGEMENTS.map(|arrangement| {
        (
            arrangement,
            texts.text(&format!("view.{}", arrangement_name(arrangement))),
        )
    });
    let changed = choice_row(
        ui,
        &texts.text("view.arrangement"),
        &mut settings.workspace.arrangement,
        &arrangements,
    );
    hint(ui, &texts.text("view.arrangement_hint"));
    changed
}

/// The quick settings of the view: the theme, the size and the language, and folded away what
/// fewer people change: the preset, the density, where the areas are chosen and the arrangement
/// of the panes. `true` if something changed.
pub fn view_controls(ui: &mut Ui, texts: &UiTexts, settings: &mut AppSettings) -> bool {
    let mut changed = theme_row(ui, texts, settings);
    changed |= size_row(ui, texts, settings);
    changed |= language_row(ui, texts, settings);
    ui.separator();
    let more = page::fold(
        ui,
        "easylabs.view.more",
        &texts.text("view.more"),
        false,
        |ui| {
            let mut changed = preset_row(ui, texts, settings);
            changed |= density_row(ui, texts, settings);
            changed |= navigation_row(ui, texts, settings);
            changed |= arrangement_row(ui, texts, settings);
            changed
        },
    );
    changed | more.unwrap_or_default()
}

/// The saved arrangements of `area`: put one back, save the present one under a name, or
/// go back to the standard arrangement. Only for the arrangement Expert. `true` if
/// something changed.
pub fn saved_layouts(
    ui: &mut Ui,
    texts: &UiTexts,
    settings: &mut AppSettings,
    area: Area,
    name: &mut String,
) -> bool {
    let mut changed = false;
    ui.add(Label::new(RichText::new(texts.text("view.saved")).strong()).selectable(false));
    let names: Vec<String> = settings
        .layouts
        .custom_for(area)
        .map(|saved| saved.name.clone())
        .collect();
    ui.horizontal_wrapped(|ui| {
        for saved in &names {
            let label = texts.format("view.use_saved", &[("name", saved.as_str())]);
            if ui.button(label).clicked() && settings.layouts.use_custom(area, saved).is_ok() {
                settings.workspace.arrangement = Arrangement::Expert;
                changed = true;
            }
        }
    });
    let label = texts.text("view.layout_name");
    ui.horizontal(|ui| {
        let field = ui.add(
            line_field(name)
                .id_salt("easylabs.layout_name")
                .hint_text(label.as_str())
                .desired_width(180.0),
        );
        field.widget_info(|| {
            egui::WidgetInfo::labeled(egui::accesskit::Role::TextInput, true, label.as_str())
        });
        let wanted = name.trim().to_owned();
        let save = ui.add_enabled(
            !wanted.is_empty(),
            egui::Button::new(texts.text("view.save")),
        );
        if save.clicked() {
            let layout = settings.layouts.layout_for(area, Arrangement::Expert);
            if settings.layouts.save_custom(&wanted, area, layout).is_ok() {
                name.clear();
                changed = true;
            }
        }
    });
    if ui.button(texts.text("view.reset")).clicked()
        && settings.layouts.expert.remove(&area).is_some()
    {
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_has_a_text_in_both_languages() {
        for language in LANGUAGES {
            let texts = UiTexts::new(language).unwrap();
            for choice in SettingChoice::all() {
                let key = choice.key();
                assert!(texts.shell().keys().any(|known| known == key), "{key}");
            }
        }
    }

    #[test]
    fn a_choice_is_put_into_the_settings() {
        let mut settings = AppSettings::default();
        SettingChoice::Size(150).apply(&mut settings);
        SettingChoice::Language(Language::De).apply(&mut settings);
        SettingChoice::Navigation(Navigation::TopBar).apply(&mut settings);
        assert_eq!(settings.appearance.scale_percent, 150);
        assert_eq!(settings.language, Some(Language::De));
        assert_eq!(settings.workspace.navigation, Navigation::TopBar);
    }

    #[test]
    fn a_step_leads_to_the_next_size_offered_and_stops_at_the_last() {
        let steps = [
            (SizeStep::Larger, 100, 125),
            (SizeStep::Larger, 130, 150),
            (SizeStep::Larger, 200, 200),
            (SizeStep::Smaller, 125, 100),
            (SizeStep::Smaller, 130, 125),
            (SizeStep::Smaller, 75, 75),
            (SizeStep::Standard, 175, 100),
        ];
        for (step, from, to) in steps {
            assert_eq!(step.size_from(from), to, "{step:?} from {from}");
        }
        // Every size the settings take lies between the first and the last one offered.
        assert_eq!(SIZES.first(), Some(&Scale::MIN));
        assert_eq!(SIZES.last(), Some(&Scale::MAX));
    }
}
