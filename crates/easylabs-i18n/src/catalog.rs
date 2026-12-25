//! The texts of one language, read from its TOML file.
//!
//! The file is a set of sections:
//!
//! - `[plural.<key>]` holds a text with the two forms `one` and `other`;
//! - `[error.<code>]` holds the explanation of an error code in the three parts `what`,
//!   `why` and `fix`; `[error.<code>.linux]` and `[error.<code>.macos]` hold those of them that
//!   read differently on that system;
//! - `[error_unknown]` holds the same three parts for a code that has no entry;
//! - `[field_value.<field>]` holds, for a field of an error, the words that stand for its
//!   values (`nodes` is put as "Bausteine"): `<value> = "<text>"`. A value may contain dots;
//!   such a text has no placeholders;
//! - every other section holds plain texts, which may sit in nested sections. The key of a
//!   text is its path with dots: `area.start`.

use crate::{I18nError, Language, System, template::Template};
use std::collections::{BTreeMap, BTreeSet};
use toml::Value;

/// The deepest nesting of sections a file may have.
const MAX_DEPTH: usize = 6;
/// The parts of an explanation, in the order they are shown.
pub(crate) const PARTS: [&str; 3] = ["what", "why", "fix"];
/// The sections of an explanation with the words for one system.
const SYSTEMS: [&str; 2] = [System::Linux.section(), System::MacOs.section()];
/// The forms of a plural text.
const FORMS: [&str; 2] = ["one", "other"];

/// A text with a singular and a plural form.
#[derive(Debug)]
pub(crate) struct Plural {
    pub(crate) one: Template,
    pub(crate) other: Template,
}

impl Plural {
    /// The placeholders of both forms together.
    pub(crate) fn placeholders(&self) -> BTreeSet<String> {
        let mut all = self.one.placeholders();
        all.extend(self.other.placeholders());
        all
    }
}

/// The three parts of an explanation: what happened, why, and what to do.
#[derive(Debug)]
pub(crate) struct ExplanationTexts {
    what: Template,
    why: Template,
    fix: Template,
    /// The parts that read differently on one system, by its section and the name of the part.
    by_system: BTreeMap<(&'static str, &'static str), Template>,
}

impl ExplanationTexts {
    /// The general parts with their names.
    fn parts(&self) -> [(&'static str, &Template); 3] {
        [("what", &self.what), ("why", &self.why), ("fix", &self.fix)]
    }

    /// What happened, why, and what to do, in the words for `system`.
    pub(crate) fn on(&self, system: System) -> [&Template; 3] {
        self.parts().map(|(part, general)| {
            self.by_system
                .get(&(system.section(), part))
                .unwrap_or(general)
        })
    }

    /// The placeholders of the three parts together, on every system.
    pub(crate) fn placeholders(&self) -> BTreeSet<String> {
        self.parts()
            .into_iter()
            .map(|(_, general)| general)
            .chain(self.by_system.values())
            .flat_map(Template::placeholders)
            .collect()
    }
}

/// All texts of one language.
#[derive(Debug)]
pub(crate) struct Catalog {
    pub(crate) texts: BTreeMap<String, Template>,
    pub(crate) plurals: BTreeMap<String, Plural>,
    pub(crate) explanations: BTreeMap<String, ExplanationTexts>,
    pub(crate) unknown: ExplanationTexts,
    /// Field name, then value, then the text that stands for the value.
    pub(crate) field_values: BTreeMap<String, BTreeMap<String, Template>>,
}

/// Whether `code` looks like `EL-<CRATE>-<NNN>`.
fn is_code(code: &str) -> bool {
    let mut pieces = code.split('-');
    let (Some("EL"), Some(origin), Some(number), None) =
        (pieces.next(), pieces.next(), pieces.next(), pieces.next())
    else {
        return false;
    };
    !origin.is_empty()
        && origin
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && number.len() == 3
        && number.bytes().all(|b| b.is_ascii_digit())
}

/// Reads one file; carries the language for the messages.
struct Reader {
    language: Language,
}

impl Reader {
    fn entry(&self, key: &str, detail: impl Into<String>) -> I18nError {
        I18nError::Entry {
            language: self.language,
            key: key.to_owned(),
            detail: detail.into(),
        }
    }

    fn template(&self, key: &str, source: &str) -> Result<Template, I18nError> {
        if source.trim().is_empty() {
            return Err(self.entry(key, "the text is empty"));
        }
        Template::parse(source).map_err(|detail| I18nError::Template {
            language: self.language,
            key: key.to_owned(),
            detail,
        })
    }

    /// The text at `name` inside `table`.
    fn text(&self, key: &str, table: &toml::Table, name: &str) -> Result<Template, I18nError> {
        let part_key = format!("{key}.{name}");
        match table.get(name).and_then(Value::as_str) {
            Some(source) => self.template(&part_key, source),
            None => Err(self.entry(&part_key, "is missing, or is not text")),
        }
    }

    /// A table that holds exactly the entries in `names`, each one text.
    fn table<'a>(
        &self,
        key: &str,
        value: &'a Value,
        names: &[&str],
    ) -> Result<&'a toml::Table, I18nError> {
        let wanted = names.join(", ");
        let table = value
            .as_table()
            .ok_or_else(|| self.entry(key, format!("must be a table with the texts {wanted}")))?;
        match table.keys().find(|name| !names.contains(&name.as_str())) {
            Some(extra) => Err(self.entry(
                key,
                format!("has an entry \"{extra}\"; only {wanted} are allowed"),
            )),
            None => Ok(table),
        }
    }

    /// An explanation; the sections `systems` in it may replace parts of it on one system.
    fn explanation(
        &self,
        key: &str,
        value: &Value,
        systems: &[&'static str],
    ) -> Result<ExplanationTexts, I18nError> {
        let table = self.table(key, value, &[&PARTS[..], systems].concat())?;
        let mut by_system = BTreeMap::new();
        for &system in systems {
            let Some(value) = table.get(system) else {
                continue;
            };
            let key = format!("{key}.{system}");
            let own = self.table(&key, value, &PARTS)?;
            if own.is_empty() {
                return Err(self.entry(&key, "is empty: leave it out, or replace a part in it"));
            }
            for part in PARTS {
                if own.contains_key(part) {
                    by_system.insert((system, part), self.text(&key, own, part)?);
                }
            }
        }
        Ok(ExplanationTexts {
            what: self.text(key, table, "what")?,
            why: self.text(key, table, "why")?,
            fix: self.text(key, table, "fix")?,
            by_system,
        })
    }

    fn plural(&self, key: &str, value: &Value) -> Result<Plural, I18nError> {
        let table = self.table(key, value, &FORMS)?;
        Ok(Plural {
            one: self.text(key, table, "one")?,
            other: self.text(key, table, "other")?,
        })
    }

    /// The words that stand for the values of the fields of errors.
    fn field_values(
        &self,
        value: &Value,
    ) -> Result<BTreeMap<String, BTreeMap<String, Template>>, I18nError> {
        let fields = value
            .as_table()
            .ok_or_else(|| self.entry("field_value", "must be a section of fields"))?;
        let mut all = BTreeMap::new();
        for (field, values) in fields {
            let key = format!("field_value.{field}");
            let table = values
                .as_table()
                .ok_or_else(|| self.entry(&key, "must be a section of values"))?;
            let mut inner = BTreeMap::new();
            for (name, text) in table {
                let entry = format!("{key}.{name}");
                let source = text
                    .as_str()
                    .ok_or_else(|| self.entry(&entry, "must be text"))?;
                let template = self.template(&entry, source)?;
                if !template.placeholders().is_empty() {
                    return Err(self.entry(&entry, "must not contain placeholders"));
                }
                inner.insert(name.clone(), template);
            }
            all.insert(field.clone(), inner);
        }
        Ok(all)
    }

    /// Reads plain texts, descending into nested sections.
    fn plain(
        &self,
        key: &str,
        value: &Value,
        depth: usize,
        into: &mut BTreeMap<String, Template>,
    ) -> Result<(), I18nError> {
        match value {
            Value::String(source) => {
                into.insert(key.to_owned(), self.template(key, source)?);
                Ok(())
            }
            Value::Table(table) if depth < MAX_DEPTH => {
                for (name, inner) in table {
                    if name.is_empty() || name.contains('.') {
                        return Err(
                            self.entry(key, format!("the name \"{name}\" is empty or has a dot"))
                        );
                    }
                    self.plain(&format!("{key}.{name}"), inner, depth + 1, into)?;
                }
                Ok(())
            }
            Value::Table(_) => Err(self.entry(key, "the sections are nested too deeply")),
            other => Err(self.entry(
                key,
                format!(
                    "must be text or a section of texts, not {}",
                    other.type_str()
                ),
            )),
        }
    }
}

impl Catalog {
    /// Reads the text file of `language`.
    pub(crate) fn parse(language: Language, source: &str) -> Result<Self, I18nError> {
        let root: toml::Table = toml::from_str(source).map_err(|error| I18nError::Toml {
            language,
            detail: error.to_string(),
        })?;
        let reader = Reader { language };
        let mut texts = BTreeMap::new();
        let mut plurals = BTreeMap::new();
        let mut explanations = BTreeMap::new();
        let mut unknown = None;
        let mut field_values = BTreeMap::new();
        for (name, value) in &root {
            match name.as_str() {
                "plural" => {
                    let table = value.as_table().ok_or_else(|| {
                        reader.entry("plural", "must be a section of plural texts")
                    })?;
                    for (key, entry) in table {
                        plurals
                            .insert(key.clone(), reader.plural(&format!("plural.{key}"), entry)?);
                    }
                }
                "error" => {
                    let table = value.as_table().ok_or_else(|| {
                        reader.entry("error", "must be a section of explanations")
                    })?;
                    for (code, entry) in table {
                        let key = format!("error.{code}");
                        if !is_code(code) {
                            return Err(
                                reader.entry(&key, "the name is not an error code like EL-IR-108")
                            );
                        }
                        let explanation = reader.explanation(&key, entry, &SYSTEMS)?;
                        explanations.insert(code.clone(), explanation);
                    }
                }
                "error_unknown" => {
                    unknown = Some(reader.explanation("error_unknown", value, &[])?);
                }
                "field_value" => field_values = reader.field_values(value)?,
                section => {
                    if matches!(value, Value::String(_)) {
                        return Err(
                            reader.entry(section, "a text must stand in a section, like [area]")
                        );
                    }
                    reader.plain(section, value, 0, &mut texts)?;
                }
            }
        }
        let unknown = unknown.ok_or_else(|| {
            reader.entry(
                "error_unknown",
                "is missing: it explains codes that have no entry of their own",
            )
        })?;
        Ok(Self {
            texts,
            plurals,
            explanations,
            unknown,
            field_values,
        })
    }

    /// The pseudo texts of this catalog ([`crate::pseudo`]), entry for entry.
    pub(crate) fn pseudo(&self) -> Self {
        let map = |templates: &BTreeMap<String, Template>| {
            templates
                .iter()
                .map(|(key, template)| (key.clone(), template.pseudo()))
                .collect()
        };
        let explain = |explanation: &ExplanationTexts| ExplanationTexts {
            what: explanation.what.pseudo(),
            why: explanation.why.pseudo(),
            fix: explanation.fix.pseudo(),
            by_system: explanation
                .by_system
                .iter()
                .map(|(of, template)| (*of, template.pseudo()))
                .collect(),
        };
        Self {
            texts: map(&self.texts),
            plurals: self
                .plurals
                .iter()
                .map(|(key, plural)| {
                    let pseudo = Plural {
                        one: plural.one.pseudo(),
                        other: plural.other.pseudo(),
                    };
                    (key.clone(), pseudo)
                })
                .collect(),
            explanations: self
                .explanations
                .iter()
                .map(|(code, explanation)| (code.clone(), explain(explanation)))
                .collect(),
            unknown: explain(&self.unknown),
            field_values: self
                .field_values
                .iter()
                .map(|(field, values)| (field.clone(), map(values)))
                .collect(),
        }
    }

    /// The placeholders of every entry, under the name the entry has in messages.
    pub(crate) fn signatures(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut all = BTreeMap::new();
        for (key, template) in &self.texts {
            all.insert(key.clone(), template.placeholders());
        }
        for (key, plural) in &self.plurals {
            all.insert(format!("plural.{key}"), plural.placeholders());
        }
        for (code, explanation) in &self.explanations {
            for (part, template) in explanation.parts() {
                all.insert(format!("error.{code}.{part}"), template.placeholders());
            }
            for ((system, part), template) in &explanation.by_system {
                all.insert(
                    format!("error.{code}.{system}.{part}"),
                    template.placeholders(),
                );
            }
        }
        for (part, template) in self.unknown.parts() {
            all.insert(format!("error_unknown.{part}"), template.placeholders());
        }
        for (field, values) in &self.field_values {
            for (value, template) in values {
                all.insert(
                    format!("field_value.{field}.{value}"),
                    template.placeholders(),
                );
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_have_the_shape_of_the_assigned_ones() {
        for good in ["EL-IR-108", "EL-API-001", "EL-CAPS-107", "EL-I18N-009"] {
            assert!(is_code(good), "{good}");
        }
        for bad in [
            "",
            "EL-IR-1",
            "EL-IR-1080",
            "EL-ir-108",
            "IR-108",
            "EL--108",
            "EL-IR-108-1",
            "EL-IR-10a",
        ] {
            assert!(!is_code(bad), "{bad}");
        }
    }
}
