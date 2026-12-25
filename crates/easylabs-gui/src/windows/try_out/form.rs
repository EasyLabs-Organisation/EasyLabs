//! The settings of an answer as a person edits them: text fields that read and write
//! numbers in the language of the window.

use easylabs_egui_kit::number::{Digits, format_number, parse_number};
use easylabs_i18n::Language;
use easylabs_workbench::TryOutSettings;

/// One setting of an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Setting {
    Temperature,
    TopK,
    TopP,
    Penalty,
    Length,
    Seed,
}

impl Setting {
    /// Every setting, in the order the window shows them.
    pub const ALL: [Self; 6] = [
        Self::Length,
        Self::Temperature,
        Self::TopK,
        Self::TopP,
        Self::Penalty,
        Self::Seed,
    ];

    /// The name in the keys of its texts, and with `-` for `_` that of the argument of the
    /// command line.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Temperature => "temperature",
            Self::TopK => "top_k",
            Self::TopP => "top_p",
            Self::Penalty => "penalty",
            Self::Length => "length",
            Self::Seed => "seed",
        }
    }

    /// The value of this setting in `settings`, as the field shows it.
    fn text(self, settings: &TryOutSettings, language: Language) -> String {
        let decimal = |value: f64| format_number(value, Digits::Exact, language);
        match self {
            Self::Temperature => decimal(settings.temperature),
            Self::TopK => settings.top_k.to_string(),
            Self::TopP => decimal(settings.top_p),
            Self::Penalty => decimal(settings.penalty),
            Self::Length => settings.length.to_string(),
            Self::Seed => settings.seed.to_string(),
        }
    }

    /// Takes `text` as the value of this setting; `false` if it is no number, or one outside
    /// the range in which the setting means something.
    fn take(self, text: &str, language: Language, settings: &mut TryOutSettings) -> bool {
        let decimal = || parse_number(text, language).ok();
        let whole = || {
            let text = text.trim();
            let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
            digits.then(|| text.parse::<u64>().ok()).flatten()
        };
        match self {
            Self::Temperature => decimal()
                .filter(|value| *value >= 0.0)
                .map(|value| settings.temperature = value),
            Self::TopP => decimal()
                .filter(|value| *value > 0.0 && *value <= 1.0)
                .map(|value| settings.top_p = value),
            Self::Penalty => decimal()
                .filter(|value| *value > 0.0)
                .map(|value| settings.penalty = value),
            Self::TopK => whole()
                .filter(|value| i64::try_from(*value).is_ok())
                .map(|value| settings.top_k = value),
            Self::Seed => whole().map(|value| settings.seed = value),
            Self::Length => whole()
                .and_then(|value| u32::try_from(value).ok())
                .filter(|value| (1..=TryOutSettings::MAX_LENGTH).contains(value))
                .map(|value| settings.length = value),
        }
        .is_some()
    }

    /// Whether `settings` holds another value than the default.
    pub fn is_set(self, settings: &TryOutSettings) -> bool {
        let shown = |settings: &TryOutSettings| self.text(settings, Language::En);
        shown(settings) != shown(&TryOutSettings::default())
    }

    /// The value for the command line, which takes numbers with a point.
    pub fn argument(self, settings: &TryOutSettings) -> String {
        match self {
            Self::Temperature => settings.temperature.to_string(),
            Self::TopP => settings.top_p.to_string(),
            Self::Penalty => settings.penalty.to_string(),
            Self::TopK | Self::Length | Self::Seed => self.text(settings, Language::En),
        }
    }
}

/// The fields of the settings.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Form {
    language: Language,
    texts: [String; 6],
}

impl Form {
    /// The fields with the default of every setting.
    pub fn new(language: Language) -> Self {
        Self::of(&TryOutSettings::default(), language)
    }

    fn of(settings: &TryOutSettings, language: Language) -> Self {
        Self {
            language,
            texts: Setting::ALL.map(|setting| setting.text(settings, language)),
        }
    }

    /// Writes the numbers in `language`; a field that holds no usable value keeps its text.
    pub fn speak(&mut self, language: Language) {
        if language == self.language {
            return;
        }
        for (setting, text) in Setting::ALL.into_iter().zip(&mut self.texts) {
            let mut settings = TryOutSettings::default();
            if setting.take(text, self.language, &mut settings) {
                *text = setting.text(&settings, language);
            }
        }
        self.language = language;
    }

    /// Every setting with the text of its field.
    pub fn fields(&mut self) -> impl Iterator<Item = (Setting, &mut String)> {
        Setting::ALL.into_iter().zip(&mut self.texts)
    }

    /// Whether the text of `setting` can be used.
    pub fn accepts(setting: Setting, text: &str, language: Language) -> bool {
        setting.take(text, language, &mut TryOutSettings::default())
    }

    /// Whether `text` stands for another value than the default of `setting`.
    pub fn changes(setting: Setting, text: &str, language: Language) -> bool {
        let mut settings = TryOutSettings::default();
        setting.take(text, language, &mut settings) && setting.is_set(&settings)
    }

    /// The settings the fields stand for; `None` while one of them cannot be used.
    pub fn settings(&self) -> Option<TryOutSettings> {
        let mut settings = TryOutSettings::default();
        Setting::ALL
            .into_iter()
            .zip(&self.texts)
            .all(|(setting, text)| setting.take(text, self.language, &mut settings))
            .then_some(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::{Form, Setting};
    use easylabs_i18n::Language;
    use easylabs_workbench::TryOutSettings;

    fn write(form: &mut Form, wanted: Setting, value: &str) {
        for (setting, text) in form.fields() {
            if setting == wanted {
                value.clone_into(text);
            }
        }
    }

    #[test]
    fn the_fields_start_with_the_answer_that_repeats() {
        for language in [Language::En, Language::De] {
            let form = Form::new(language);
            assert_eq!(form.settings(), Some(TryOutSettings::default()));
        }
    }

    #[test]
    fn a_setting_keeps_its_value_when_the_language_changes() {
        let mut form = Form::new(Language::De);
        write(&mut form, Setting::Temperature, "0,7");
        write(&mut form, Setting::TopP, "viel");
        form.speak(Language::En);
        let texts: Vec<String> = form.fields().map(|(_, text)| text.clone()).collect();
        assert!(texts.contains(&"0.7".to_owned()), "{texts:?}");
        assert!(texts.contains(&"viel".to_owned()), "{texts:?}");
        assert_eq!(form.settings(), None, "one field holds no number");
        write(&mut form, Setting::TopP, "0.9");
        let settings = form.settings().unwrap();
        assert_eq!((settings.temperature, settings.top_p), (0.7, 0.9));
        assert!(Setting::Temperature.is_set(&settings));
        assert!(!Setting::Length.is_set(&settings));
        assert_eq!(Setting::Temperature.argument(&settings), "0.7");
    }

    #[test]
    fn a_value_outside_its_range_is_not_taken() {
        for (setting, refused, taken) in [
            (Setting::Temperature, "-1", "0"),
            (Setting::TopK, "2.5", "40"),
            (Setting::TopP, "0", "1"),
            (Setting::Penalty, "0", "1.2"),
            (Setting::Length, "2049", "2048"),
            (Setting::Length, "0", "1"),
            (Setting::Seed, "-3", "18446744073709551615"),
        ] {
            assert!(
                !Form::accepts(setting, refused, Language::En),
                "{setting:?}"
            );
            assert!(Form::accepts(setting, taken, Language::En), "{setting:?}");
        }
    }
}
