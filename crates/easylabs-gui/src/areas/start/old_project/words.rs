//! The texts of the page: its own text files (`locales/old_project.*.toml`), then those of
//! the window and of EasyLabs.
//!
//! The import says in English sentences why it leaves something out. The English text file
//! holds each of them word for word, so that the page finds a sentence again and shows it in
//! its own language. A sentence that is not in the file is shown as the import wrote it.

use crate::UiTexts;
use easylabs_i18n::{I18nError, Language, Texts, Translator};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The English texts of the page, embedded when the crate is built.
const ENGLISH: &str = include_str!("../../../../locales/old_project.en.toml");
/// The German texts of the page, embedded when the crate is built.
const GERMAN: &str = include_str!("../../../../locales/old_project.de.toml");

/// The section of the sentences that say why.
const REASON: &str = "reason.";
/// The section of the values that are words of the import.
const VALUE: &str = "value.";

/// Characters no text holds; they mark a gap of a sentence while it is taken apart.
const OPEN: char = '\u{e000}';
const CLOSE: char = '\u{e001}';

/// The texts of the page in both languages, read and checked once.
fn page_texts() -> Result<&'static Texts, I18nError> {
    static TEXTS: OnceLock<Result<Texts, I18nError>> = OnceLock::new();
    TEXTS
        .get_or_init(|| Texts::from_sources(ENGLISH, GERMAN))
        .as_ref()
        .map_err(Clone::clone)
}

/// A sentence of the import with gaps it fills in, taken apart.
struct Pattern {
    key: &'static str,
    /// What stands before the first gap.
    start: String,
    /// The name of each gap, and what stands between it and the next.
    gaps: Vec<(String, String)>,
}

impl Pattern {
    fn of(english: &Translator<'static>, key: &'static str) -> Self {
        let names = english.placeholders(key).unwrap_or_default();
        let marks: Vec<String> = names
            .iter()
            .map(|name| format!("{OPEN}{name}{CLOSE}"))
            .collect();
        let args: Vec<(&str, &str)> = names
            .iter()
            .zip(&marks)
            .map(|(name, mark)| (name.as_str(), mark.as_str()))
            .collect();
        let text = english.format(key, &args);
        let mut pieces = text.split(OPEN);
        let start = pieces.next().unwrap_or_default().to_owned();
        let gaps = pieces
            .filter_map(|piece| piece.split_once(CLOSE))
            .map(|(name, after)| (name.to_owned(), after.to_owned()))
            .collect();
        Self { key, start, gaps }
    }

    /// What stands in each gap of `sentence`, or `None` if it is another sentence.
    fn read<'a>(&'a self, sentence: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
        let mut rest = sentence.strip_prefix(self.start.as_str())?;
        let (last, before) = self.gaps.split_last()?;
        let mut found = Vec::with_capacity(self.gaps.len());
        for (name, after) in before {
            let (value, behind) = rest.split_once(after.as_str())?;
            found.push((name.as_str(), value));
            rest = behind;
        }
        found.push((last.0.as_str(), rest.strip_suffix(last.1.as_str())?));
        Some(found)
    }
}

/// The sentences and the words of the import, as the English text file lists them.
#[derive(Default)]
struct Sentences {
    /// The sentences without a gap, with their keys.
    whole: BTreeMap<String, &'static str>,
    gapped: Vec<Pattern>,
}

fn sentences() -> &'static Sentences {
    static SENTENCES: OnceLock<Sentences> = OnceLock::new();
    SENTENCES.get_or_init(|| {
        let mut all = Sentences::default();
        let Ok(texts) = page_texts() else {
            return all;
        };
        let english = texts.translator(Language::En);
        for key in english.keys() {
            if !key.starts_with(REASON) && !key.starts_with(VALUE) {
                continue;
            }
            let pattern = Pattern::of(&english, key);
            if pattern.gaps.is_empty() {
                all.whole.insert(pattern.start, key);
            } else {
                all.gapped.push(pattern);
            }
        }
        // A sentence around another one comes first: the one inside may have gaps too.
        all.gapped.sort_by_key(|pattern| !pattern.start.is_empty());
        all
    })
}

/// The texts of the page in the language of the window, chosen anew each frame so that a
/// change of language shows at once.
#[derive(Clone, Copy)]
pub(super) struct Words<'a> {
    own: Translator<'static>,
    pub(super) window: &'a UiTexts,
}

impl<'a> Words<'a> {
    /// The texts in the language of `window`.
    pub(super) fn new(window: &'a UiTexts) -> Result<Self, I18nError> {
        let own = page_texts()?.translator(window.language());
        Ok(Self { own, window })
    }

    /// The text `key` of the page.
    pub(super) fn t(&self, key: &str) -> String {
        self.own.text(key)
    }

    /// The text `key` of the page with its placeholders filled in.
    pub(super) fn f(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.own.format(key, args)
    }

    /// The plural text `key` of the page for `count`.
    pub(super) fn n(&self, key: &str, count: u64, args: &[(&str, &str)]) -> String {
        self.own.plural(key, count, args)
    }

    /// The text `key` of EasyLabs, which the command line and the window share.
    pub(super) fn general(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.window.general().format(key, args)
    }

    /// `reason`, a sentence of the import that says why, in the language of the window, as a
    /// sentence of its own.
    pub(super) fn reason(&self, reason: &str) -> String {
        let said = self.sentence(reason);
        let mut letters = said.chars();
        let Some(first) = letters.next() else {
            return said;
        };
        let end = if said.ends_with(['.', '!', '?', '…']) {
            ""
        } else {
            "."
        };
        format!("{}{}{end}", first.to_uppercase(), letters.as_str())
    }

    /// `value` of a report in the language of the window, if it is a word of the import and
    /// not one of an old file.
    pub(super) fn value(&self, value: &str) -> String {
        self.own_words(VALUE, value)
    }

    /// The name of `field` of a report: what it lists that is no field of a file stands in
    /// brackets, such as `(loss)` or the path of a new file.
    pub(super) fn field(&self, field: &str) -> String {
        let Some(name) = in_brackets(field) else {
            return field.to_owned();
        };
        let key = format!("field.{}", name.replace(' ', "_"));
        if self.own.placeholders(&key).is_some() {
            self.t(&key)
        } else {
            name.to_owned()
        }
    }

    /// [`reason`](Self::reason) as the import writes it: a part of a sentence.
    fn sentence(&self, reason: &str) -> String {
        // The one place where the import joins several reasons.
        const NAMES: &str = "it would name ";
        if let Some((first, more)) = reason.split_once("; it would name ") {
            let more = self.sentence(&format!("{NAMES}{more}"));
            return format!("{}; {more}", self.sentence(first));
        }
        self.own_words(REASON, reason)
    }

    /// `text` of the import, if it stands in `section` of the English file, in the language of
    /// the window.
    fn own_words(&self, section: &str, text: &str) -> String {
        if self.window.language() == Language::En {
            return text.to_owned();
        }
        let all = sentences();
        if let Some(key) = all.whole.get(text).filter(|key| key.starts_with(section)) {
            return self.t(key);
        }
        for pattern in &all.gapped {
            if !pattern.key.starts_with(section) {
                continue;
            }
            let Some(found) = pattern.read(text) else {
                continue;
            };
            let values: Vec<(&str, String)> = found
                .into_iter()
                .map(|(name, value)| match name {
                    // Gaps that hold a sentence of the import again.
                    "why" | "reason" | "by" | "damage" => (name, self.sentence(value)),
                    _ => (name, value.to_owned()),
                })
                .collect();
            let args: Vec<(&str, &str)> = values
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect();
            return self.f(pattern.key, &args);
        }
        text.to_owned()
    }
}

/// What stands in the brackets of `field`, if it is a name in brackets.
pub(super) fn in_brackets(field: &str) -> Option<&str> {
    field.strip_prefix('(')?.strip_suffix(')')
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_core::old_files::{Handling, LegacyLimits, MigrationOptions, formats, migrate};
    use easylabs_ir::{Hardware, SafetyProfile};
    use std::path::Path;

    fn german() -> UiTexts {
        UiTexts::new(Language::De).unwrap()
    }

    /// The sources of the page that name keys.
    const SOURCES: [&str; 6] = [
        include_str!("closing.rs"),
        include_str!("failure.rs"),
        include_str!("lines.rs"),
        include_str!("mod.rs"),
        include_str!("overview.rs"),
        include_str!("report.rs"),
    ];

    /// Whether the literal `text` looks like a key: lower-case words joined by dots that are
    /// neither the name of a file nor the id of a widget.
    fn is_key(text: &str) -> bool {
        let words = text.split('.').all(|word| {
            !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        });
        let file = [".json", ".txt"].iter().any(|end| text.ends_with(end));
        words && text.contains('.') && !file && !text.starts_with("old_project.")
    }

    #[test]
    fn every_key_named_in_the_sources_has_a_text_in_both_languages() {
        let mut missing = Vec::new();
        for language in [Language::En, Language::De] {
            let window = UiTexts::new(language).unwrap();
            let words = Words::new(&window).unwrap();
            let literals = SOURCES
                .iter()
                .flat_map(|source| source.split('"').skip(1).step_by(2));
            for key in literals.filter(|text| is_key(text)) {
                // A section is named for the texts in it.
                let first = format!("{key}.what");
                let own = [words.t(key), words.t(&first), window.text(key)];
                if own.iter().all(|text| text.starts_with("[missing text")) {
                    missing.push(format!("{language:?}: {key}"));
                }
            }
        }
        assert!(missing.is_empty(), "keys without a text: {missing:#?}");
    }

    #[test]
    fn every_note_of_an_old_format_has_a_german_text() {
        let window = german();
        let words = Words::new(&window).unwrap();
        for format in formats() {
            assert_ne!(words.sentence(format.note), format.note, "{}", format.id);
        }
    }

    /// Takes every sample of the old formats over, and two files whose names cannot stay, and
    /// looks for each reason in the table, so that a sentence that changes in the import is
    /// missed here and not on the page.
    #[test]
    fn every_reason_of_a_take_over_has_a_german_text() {
        let samples =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-legacy-import/tests/data");
        let scratch = std::env::temp_dir().join(format!("easylabs-reasons-{}", std::process::id()));
        let named = scratch.join("named");
        std::fs::create_dir_all(&named).unwrap();
        let graph = samples.join("classic/Qwen_Beispielprojekt.json");
        for name in ["a.layout".to_owned(), "a".repeat(80)] {
            std::fs::copy(&graph, named.join(format!("{name}.json"))).unwrap();
        }
        let options = MigrationOptions {
            name: "Lab".to_owned(),
            logical_processors: Some(8),
        };
        let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
        let limits = LegacyLimits::from_limits(&limits);
        let taken = [(&samples, "new"), (&named, "new-named")].map(|(old, new)| {
            let new = scratch.join(new);
            std::fs::create_dir(&new).unwrap();
            migrate(old, &new, &options, &limits)
        });
        std::fs::remove_dir_all(&scratch).unwrap();
        let taken = taken.map(Result::unwrap);

        let mut reasons: Vec<&str> = Vec::new();
        let surveyed = taken.iter().flat_map(|taken| &taken.survey.files);
        reasons.extend(surveyed.map(|file| match &file.handling {
            Handling::Full { assumed } => assumed.as_str(),
            Handling::Partial { lost } => lost.as_str(),
            Handling::ViewOnly { reason }
            | Handling::Unsupported { reason }
            | Handling::Unknown { reason } => reason.as_str(),
        }));
        for file in taken.iter().flat_map(|taken| &taken.files) {
            reasons.extend(file.not_copied.as_deref());
            for report in &file.reports {
                let items = report.lost.iter().chain(&report.assumed);
                reasons.extend(items.map(|item| item.reason.as_str()));
            }
        }
        assert!(reasons.len() > 100, "the samples lose many fields");
        reasons.sort_unstable();
        reasons.dedup();
        let window = german();
        let words = Words::new(&window).unwrap();
        let missing: Vec<&&str> = reasons
            .iter()
            .filter(|reason| words.sentence(reason) == **reason)
            .collect();
        assert!(missing.is_empty(), "without a German text: {missing:#?}");
    }

    #[test]
    fn every_sentence_of_the_table_is_found_again() {
        let english = page_texts().unwrap().translator(Language::En);
        let window = german();
        let words = Words::new(&window).unwrap();
        for key in english.keys() {
            let Some(section) = [REASON, VALUE].into_iter().find(|one| key.starts_with(one)) else {
                continue;
            };
            // The gaps are filled with words of no sentence.
            let names = english.placeholders(key).unwrap();
            let args: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "x7")).collect();
            let said = english.format(key, &args);
            let found = words.own_words(section, &said);
            assert_eq!(found, words.f(key, &args), "{key}");
        }
    }

    #[test]
    fn a_sentence_inside_another_is_translated_too() {
        let window = german();
        let words = Words::new(&window).unwrap();
        let lost = "it could not be converted (EL-LEGACY-005); only the unchanged copy \
                    legacy-import/original/a.json keeps it";
        assert_eq!(
            words.reason(lost),
            "Sie ließ sich nicht umwandeln (EL-LEGACY-005); nur die unveränderte Kopie \
             legacy-import/original/a.json enthält sie noch."
        );
        let carried = "no dataset could be made of it (EL-LEGACY-005) (it was to be carried by \
                       the dataset import (dataset_from_text_job))";
        assert_eq!(
            words.reason(carried),
            "Daraus ließ sich kein Datensatz machen (EL-LEGACY-005) (übernehmen sollte es: der \
             Import für Datensätze (dataset_from_text_job))."
        );
        let two = "it would name a.json, which this migration did not write; it would name \
                   b.json, which could not be made from the old files";
        let said = words.reason(two);
        assert!(said.contains("a.json") && said.contains("b.json"), "{said}");
        assert!(!said.contains("would"), "{said}");
    }

    #[test]
    fn what_the_table_does_not_know_stays_as_it_is() {
        let window = german();
        let words = Words::new(&window).unwrap();
        assert_eq!(words.reason("a new reason"), "A new reason.");
        assert_eq!(words.value("\"no\""), "\"no\"", "a text of an old file");
        assert_eq!(words.value("no"), "nein");
        assert_eq!(words.field("(loss)"), "Verlust");
        assert_eq!(words.field("(graphs/a.json)"), "graphs/a.json");
        assert_eq!(words.field("training.lr"), "training.lr");
    }
}
