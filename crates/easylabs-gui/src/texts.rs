//! The texts of the window in the language chosen, from three sources: the texts of
//! EasyLabs (`easylabs-i18n`) with those of the forms and diagnoses of the workbench, those
//! of the actions (`easylabs-workbench`) and those of the window frame
//! (`locales/shell.*.toml` of this crate).

use crate::{GuiError, TimeZone, world_time};
use easylabs_i18n::{I18nError, Language, Texts, Translator};
use easylabs_workbench::{KeyChord, Msg, action_texts, shortcut_label, workbench_texts};
use std::collections::HashSet;
use std::sync::OnceLock;

/// The English texts of the window frame, embedded when the crate is built.
const ENGLISH: &str = include_str!("../locales/shell.en.toml");
/// The German texts of the window frame, embedded when the crate is built.
const GERMAN: &str = include_str!("../locales/shell.de.toml");

/// The code for a checkpoint that an earlier revision of the built-in blocks wrote. Its
/// general explanation names both revisions, which a failure carries only in its message.
pub(crate) const OTHER_BLOCKS: &str = "EL-ENGINE-029";

/// The code for a run that would be computed on another device than so far. Its general explanation
/// names both devices, which a failure carries only in its message.
pub(crate) const OTHER_DEVICE: &str = "EL-CORE-026";

/// The code for a run that another engine made. Its general explanation names both engines, which
/// a failure carries only in its message.
pub(crate) const OTHER_ENGINE: &str = "EL-CORE-016";

/// The code for a worker that ended before it was done. Its general explanation names how it
/// ended, which a failure carries only in its message.
pub(crate) const WORKER_STOPPED: &str = "EL-CORE-013";

/// The arrows in the names of keys, and the keys of their names in words.
const ARROWS: [(char, &str); 4] = [
    ('\u{2190}', "key_word.left"),
    ('\u{2191}', "key_word.up"),
    ('\u{2192}', "key_word.right"),
    ('\u{2193}', "key_word.down"),
];

/// The texts of the window frame in both languages, read and checked once.
pub fn shell_texts() -> Result<&'static Texts, I18nError> {
    static TEXTS: OnceLock<Result<Texts, I18nError>> = OnceLock::new();
    TEXTS
        .get_or_init(|| Texts::from_sources(ENGLISH, GERMAN))
        .as_ref()
        .map_err(Clone::clone)
}

/// Every text the window draws, in one language.
///
/// A key is looked up where it lives: the texts of the window frame, then those of the
/// actions, then the texts of EasyLabs. Missing keys show as a visible marker, never as a
/// crash.
#[derive(Debug, Clone)]
pub struct UiTexts {
    language: Language,
    general: Translator<'static>,
    actions: Translator<'static>,
    actions_english: Translator<'static>,
    shell: Translator<'static>,
    shell_english: Translator<'static>,
    shell_keys: HashSet<&'static str>,
    action_keys: HashSet<&'static str>,
    plain_keys: bool,
    /// The zone times are shown in.
    pub(crate) zone: TimeZone,
    mac_keys: bool,
}

impl UiTexts {
    /// The texts in `language`.
    pub fn new(language: Language) -> Result<Self, GuiError> {
        let failed = |error: I18nError| GuiError::Texts {
            reason: format!("{}: {error}", error.code()),
        };
        // The texts of EasyLabs together with those of the forms, places and diagnoses of
        // the workbench, which the areas hand the window as messages.
        let general = workbench_texts().map_err(failed)?.translator(language);
        let actions = action_texts().map_err(failed)?;
        let shell = shell_texts().map_err(failed)?;
        let keys = |translator: Translator<'static>| -> HashSet<&'static str> {
            translator.keys().chain(translator.plural_keys()).collect()
        };
        let shell_now = shell.translator(language);
        let actions_now = actions.translator(language);
        Ok(Self {
            language,
            general,
            actions: actions_now,
            actions_english: actions.translator(Language::En),
            shell: shell_now,
            shell_english: shell.translator(Language::En),
            shell_keys: keys(shell_now),
            action_keys: keys(actions_now),
            plain_keys: false,
            zone: world_time,
            mac_keys: false,
        })
    }

    /// The same texts, showing times in `zone` instead of world time.
    pub fn with_time_zone(mut self, zone: TimeZone) -> Self {
        self.zone = zone;
        self
    }

    /// The same texts, naming the arrow keys in words if `plain` is set: egui's built-in
    /// fonts have no arrows, so the window asks for this when its own fonts are missing.
    pub fn with_plain_keys(mut self, plain: bool) -> Self {
        self.plain_keys = plain;
        self
    }

    /// Whether the arrow keys are named in words.
    pub fn plain_keys(&self) -> bool {
        self.plain_keys
    }

    /// The same texts, naming the keys as a Mac does if `mac` is set: `⇧⌘Z`. The signs are only in
    /// the fonts of the window, as the arrows are.
    pub fn with_mac_keys(mut self, mac: bool) -> Self {
        self.mac_keys = mac;
        self
    }

    /// The name of `chord` as people read it on the keyboard: `Ctrl+Shift+Z`.
    pub fn key_label(&self, chord: &KeyChord) -> String {
        if self.mac_keys && !self.plain_keys {
            return crate::mac_keys::label(chord, &self.actions);
        }
        let label = shortcut_label(chord, &self.actions);
        if !self.plain_keys {
            return label;
        }
        ARROWS.iter().fold(label, |label, (arrow, key)| {
            if label.contains(*arrow) {
                label.replace(*arrow, &self.text(key))
            } else {
                label
            }
        })
    }

    /// The language of the texts.
    pub fn language(&self) -> Language {
        self.language
    }

    /// The text `key` without values.
    pub fn text(&self, key: &str) -> String {
        self.translator_for(key).text(key)
    }

    /// The text `key` with its placeholders filled in.
    pub fn format(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.translator_for(key).format(key, args)
    }

    /// `message` in the language of the texts.
    pub fn msg(&self, message: &Msg) -> String {
        message.render(&self.translator_for(message.key()))
    }

    /// The texts of the actions, for the palette and the key names.
    pub fn actions(&self) -> &Translator<'static> {
        &self.actions
    }

    /// The texts of the actions in English, which the palette searches as well.
    pub fn actions_english(&self) -> &Translator<'static> {
        &self.actions_english
    }

    /// The texts of the window frame.
    pub fn shell(&self) -> &Translator<'static> {
        &self.shell
    }

    /// The texts of the window frame in English.
    pub fn shell_english(&self) -> &Translator<'static> {
        &self.shell_english
    }

    /// The texts of EasyLabs.
    pub fn general(&self) -> &Translator<'static> {
        &self.general
    }

    /// What the explanation of `code` says in the language of the texts. A part that names a
    /// value only the message of the core carries is left out, or said in general.
    pub(crate) fn explained(&self, code: &str) -> Explained {
        self.explained_with(code, &[])
    }

    /// The same with the values of the error, by name.
    pub(crate) fn explained_with(&self, code: &str, values: &[(String, String)]) -> Explained {
        let general = Explained::unknown(self);
        let values: Vec<(&str, &str)> = values
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let found = self.general.explain(code, &values);
        if !found.known {
            return general;
        }
        let whole = |part: String| (!part.contains("[missing")).then_some(part);
        Explained {
            known: true,
            what: whole(found.what).unwrap_or(general.what),
            why: whole(found.why).unwrap_or_default(),
            fix: whole(found.fix).unwrap_or(general.fix),
        }
    }

    /// What went wrong, why, and how to fix it for a failure with the code [`OTHER_BLOCKS`], in
    /// the words of the section `<doing>.other_blocks`; none for any other `code`.
    pub(crate) fn other_blocks(&self, code: &str, doing: &str) -> Option<(String, String, String)> {
        let part = |name: &str| self.text(&format!("{doing}.other_blocks.{name}"));
        (code == OTHER_BLOCKS).then(|| (part("what"), part("why"), part("fix")))
    }

    /// What went wrong, why, and how to fix it for a failure whose general explanation names what
    /// only its message carries, said without that ([`OTHER_DEVICE`], [`OTHER_ENGINE`],
    /// [`WORKER_STOPPED`]); none for any other `code`.
    pub(crate) fn without_values(&self, code: &str) -> Option<(String, String, String)> {
        let section = match code {
            OTHER_DEVICE => "train.other_device",
            OTHER_ENGINE => "train.other_engine",
            WORKER_STOPPED => "train.worker_stopped",
            _ => return None,
        };
        let part = |name: &str| self.text(&format!("{section}.{name}"));
        Some((part("what"), part("why"), part("fix")))
    }

    /// The name of a language in its own words.
    pub fn language_name(&self, language: Language) -> String {
        self.text(match language {
            Language::En => "language.en",
            Language::De => "language.de",
        })
    }

    fn translator_for(&self, key: &str) -> Translator<'static> {
        if self.shell_keys.contains(key) {
            self.shell
        } else if self.action_keys.contains(key) {
            self.actions
        } else {
            self.general
        }
    }
}

/// The explanation of an error code in one language, without marks of missing values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Explained {
    /// Whether the texts know the code; if not, the parts speak in general.
    pub(crate) known: bool,
    /// What happened.
    pub(crate) what: String,
    /// Why it happened; empty when only the message of the core knows.
    pub(crate) why: String,
    /// What the person can do.
    pub(crate) fix: String,
}

impl Explained {
    /// What is said of a code without an explanation.
    fn unknown(texts: &UiTexts) -> Self {
        Self {
            known: false,
            what: texts.text("failure.what"),
            why: String::new(),
            fix: texts.text("failure.fix"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texts_of_the_frame_load_in_both_languages() {
        let english = UiTexts::new(Language::En).unwrap();
        let german = UiTexts::new(Language::De).unwrap();
        assert_eq!(english.text("shell.ready"), "Ready");
        assert_eq!(german.text("shell.ready"), "Bereit");
    }

    #[test]
    fn an_explanation_shows_no_mark_of_a_value_that_is_missing() {
        for language in [Language::En, Language::De] {
            let texts = UiTexts::new(language).unwrap();
            let folder = texts.explained("EL-CORE-003");
            assert!(folder.known && !folder.why.is_empty());
            // The explanation of this code names the template that was asked for.
            let template = texts.explained("EL-CORE-004");
            assert!(template.known);
            let unknown = texts.explained("EL-NONE");
            assert!(!unknown.known);
            for part in [
                template.what,
                template.why,
                template.fix,
                unknown.what,
                unknown.fix,
            ] {
                assert!(!part.contains("[missing"), "{part}");
            }
        }
    }

    #[test]
    fn without_arrows_in_the_fonts_the_arrow_keys_are_named_in_words() {
        let chord = KeyChord::parse("Alt+ArrowLeft").unwrap();
        let german = UiTexts::new(Language::De).unwrap();
        assert_eq!(german.key_label(&chord), "Alt+\u{2190}");
        let plain = german.with_plain_keys(true);
        assert_eq!(plain.key_label(&chord), "Alt+Links");
        let english = UiTexts::new(Language::En).unwrap().with_plain_keys(true);
        assert_eq!(english.key_label(&chord), "Alt+Left");
    }

    #[test]
    fn a_key_is_found_where_it_lives() {
        let german = UiTexts::new(Language::De).unwrap();
        assert_eq!(german.text("area.train"), "Trainieren");
        assert_eq!(german.text("action_title.undo"), "Rückgängig");
        assert_eq!(
            german.format("shell.project", &[("name", "x")]),
            "Projekt x"
        );
    }
}
