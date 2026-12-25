//! Asking for texts.

use crate::{
    Explanation, I18nError, Language, System,
    catalog::Catalog,
    plural::Form,
    template::{Rendered, Template, missing_text_marker},
};
use std::collections::BTreeSet;

/// The name of the number a plural text is about; the call gives it, not the caller.
const COUNT: &str = "count";

/// The texts of one language.
///
/// There are two ways to ask for a text. The functions without a prefix (`text`, `format`,
/// `plural`, `explain`) always return a string: where the key or a value is missing, the
/// string holds a visible marker such as `[missing: node]`, so that a gap in the texts
/// shows up on screen and never ends in a crash. The functions that start with `try_`
/// return an error instead, and are for tests and tools that must find such gaps.
///
/// Values are given as a list of name and value: `&[("node", "head")]`.
#[derive(Debug, Clone, Copy)]
pub struct Translator<'a> {
    language: Language,
    catalog: &'a Catalog,
}

/// The value of `name` in `args`; the first one wins if a name is given twice.
fn find(args: &[(&str, &str)], name: &str) -> Option<String> {
    args.iter()
        .find(|(given, _)| *given == name)
        .map(|(_, value)| (*value).to_owned())
}

impl Translator<'static> {
    /// The texts that ship with the crate, in `language`.
    pub fn builtin(language: Language) -> Result<Self, I18nError> {
        Ok(crate::Texts::builtin()?.translator(language))
    }
}

impl<'a> Translator<'a> {
    pub(crate) fn new(language: Language, catalog: &'a Catalog) -> Self {
        Self { language, catalog }
    }

    /// The language of the texts.
    pub fn language(&self) -> Language {
        self.language
    }

    /// The keys of all plain texts, in the order of their names.
    pub fn keys(&self) -> impl Iterator<Item = &'a str> + use<'a> {
        self.catalog.texts.keys().map(String::as_str)
    }

    /// The keys of all plural texts, in the order of their names.
    pub fn plural_keys(&self) -> impl Iterator<Item = &'a str> + use<'a> {
        self.catalog.plurals.keys().map(String::as_str)
    }

    /// The error codes that have an explanation, in the order of their names.
    pub fn explained_codes(&self) -> impl Iterator<Item = &'a str> + use<'a> {
        self.catalog.explanations.keys().map(String::as_str)
    }

    /// The names a call has to give values for in the text or plural text `key`, sorted.
    /// For a plural text the count is not among them. `None` if there is no such text.
    pub fn placeholders(&self, key: &str) -> Option<Vec<String>> {
        if let Some(template) = self.catalog.texts.get(key) {
            return Some(template.placeholders().into_iter().collect());
        }
        self.catalog.plurals.get(key).map(|plural| {
            plural
                .placeholders()
                .into_iter()
                .filter(|name| name != COUNT)
                .collect()
        })
    }

    /// The names the explanation of `code` uses, on one system or another, sorted. `None` for a
    /// code without an entry.
    pub fn error_placeholders(&self, code: &str) -> Option<Vec<String>> {
        self.catalog
            .explanations
            .get(code)
            .map(|texts| texts.placeholders().into_iter().collect())
    }

    /// A text without placeholders. Same as [`format`](Self::format) with no values.
    pub fn text(&self, key: &str) -> String {
        self.format(key, &[])
    }

    /// The text `key` with its placeholders filled in. Values the text has no placeholder
    /// for are ignored; a placeholder without a value, and an unknown key, show as markers.
    pub fn format(&self, key: &str, args: &[(&str, &str)]) -> String {
        match self.catalog.texts.get(key) {
            Some(template) => template.render(&|name| find(args, name)).text,
            None => missing_text_marker(key),
        }
    }

    /// Like [`format`](Self::format), but an unknown key, a plural key, a placeholder
    /// without a value and a value without a placeholder are errors.
    pub fn try_format(&self, key: &str, args: &[(&str, &str)]) -> Result<String, I18nError> {
        let template = match self.catalog.texts.get(key) {
            Some(template) => template,
            None if self.catalog.plurals.contains_key(key) => {
                return Err(I18nError::WrongKind {
                    key: key.to_owned(),
                    expected: "plain",
                    found: "plural",
                });
            }
            None => {
                return Err(I18nError::UnknownKey {
                    key: key.to_owned(),
                });
            }
        };
        let rendered = template.render(&|name| find(args, name));
        check_call(key, &template.placeholders(), &rendered, args)?;
        Ok(rendered.text)
    }

    /// The plural text `key` in the form that fits `count`, with `{count}` and the other
    /// placeholders filled in. Gaps show as markers, as in [`format`](Self::format).
    pub fn plural(&self, key: &str, count: u64, args: &[(&str, &str)]) -> String {
        match self.catalog.plurals.get(key) {
            Some(plural) => {
                let template = self.form(plural, count);
                template
                    .render(&|name| value_with_count(name, count, args))
                    .text
            }
            None => missing_text_marker(key),
        }
    }

    /// Like [`plural`](Self::plural), but errors as in [`try_format`](Self::try_format). The
    /// count belongs to the call, so giving a value for `count` is an error too.
    pub fn try_plural(
        &self,
        key: &str,
        count: u64,
        args: &[(&str, &str)],
    ) -> Result<String, I18nError> {
        let plural = match self.catalog.plurals.get(key) {
            Some(plural) => plural,
            None if self.catalog.texts.contains_key(key) => {
                return Err(I18nError::WrongKind {
                    key: key.to_owned(),
                    expected: "plural",
                    found: "plain",
                });
            }
            None => {
                return Err(I18nError::UnknownKey {
                    key: key.to_owned(),
                });
            }
        };
        let template = self.form(plural, count);
        let rendered = template.render(&|name| value_with_count(name, count, args));
        let mut allowed = plural.placeholders();
        allowed.remove(COUNT);
        if args.iter().any(|(name, _)| *name == COUNT) {
            return Err(I18nError::UnexpectedPlaceholder {
                key: key.to_owned(),
                name: COUNT.to_owned(),
            });
        }
        check_call(key, &allowed, &rendered, args)?;
        Ok(rendered.text)
    }

    fn form<'p>(&self, plural: &'p crate::catalog::Plural, count: u64) -> &'p Template {
        match Form::of(self.language, count) {
            Form::One => &plural.one,
            Form::Other => &plural.other,
        }
    }

    /// The explanation of an error: what happened, why, and what to do.
    ///
    /// `code` is the stable code of the error, `fields` its fields as name and value: the
    /// values are the `Display` text of the fields of the error kind, for example
    /// `("node", "head")`. Values that name a kind of thing (`("what", "nodes")`) are put
    /// into the language of the text. Fields the explanation does not use are ignored; a
    /// field it needs and does not get shows as a marker. A code without an entry gets a
    /// general message that names the code (`known` is then false).
    ///
    /// The words are those for the system this program runs on.
    pub fn explain(&self, code: &str, fields: &[(&str, &str)]) -> Explanation {
        self.explain_on(System::here(), code, fields)
    }

    /// [`explain`](Self::explain) in the words for `system`.
    pub fn explain_on(&self, system: System, code: &str, fields: &[(&str, &str)]) -> Explanation {
        let (texts, known) = match self.catalog.explanations.get(code) {
            Some(texts) => (texts, true),
            None => (&self.catalog.unknown, false),
        };
        let localized: Vec<(&str, String)> = fields
            .iter()
            .map(|(name, value)| (*name, self.field_value(name, value)))
            .collect();
        let value = |name: &str| -> Option<String> {
            if name == "code" {
                return Some(code.to_owned());
            }
            localized
                .iter()
                .find(|(given, _)| *given == name)
                .map(|(_, value)| value.clone())
        };
        let part = |template: &Template| template.render(&value).text;
        let [what, why, fix] = texts.on(system);
        Explanation {
            code: code.to_owned(),
            known,
            what: part(what),
            why: part(why),
            fix: part(fix),
        }
    }

    /// `value` as the words the section `[field_value.<name>]` has for it, else as it is.
    fn field_value(&self, name: &str, value: &str) -> String {
        match self
            .catalog
            .field_values
            .get(name)
            .and_then(|values| values.get(value))
        {
            Some(template) => template.render(&|_| None).text,
            None => value.to_owned(),
        }
    }
}

/// The value of a placeholder of a plural text: the count, or a value of the call.
fn value_with_count(name: &str, count: u64, args: &[(&str, &str)]) -> Option<String> {
    if name == COUNT {
        Some(count.to_string())
    } else {
        find(args, name)
    }
}

/// Checks that the call gave a value for every placeholder that was filled in, and gave
/// none for a name the text does not have.
fn check_call(
    key: &str,
    allowed: &BTreeSet<String>,
    rendered: &Rendered,
    args: &[(&str, &str)],
) -> Result<(), I18nError> {
    if let Some(name) = rendered.missing.first() {
        return Err(I18nError::MissingPlaceholder {
            key: key.to_owned(),
            name: name.clone(),
        });
    }
    match args.iter().find(|(name, _)| !allowed.contains(*name)) {
        Some((name, _)) => Err(I18nError::UnexpectedPlaceholder {
            key: key.to_owned(),
            name: (*name).to_owned(),
        }),
        None => Ok(()),
    }
}
