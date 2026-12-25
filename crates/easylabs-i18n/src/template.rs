//! A text with named placeholders: `Node {node} expected {expected}.`
//!
//! A placeholder is a lower-case name in braces. `{{` and `}}` stand for a literal brace.
//! Values are inserted as they are and never read as placeholders themselves.

use std::collections::BTreeSet;

/// One piece of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Placeholder(String),
}

/// A text, cut into literal pieces and placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Template {
    segments: Vec<Segment>,
}

/// A rendered text and the placeholders that had no value.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Rendered {
    /// The text, with a visible marker where a value was missing.
    pub(crate) text: String,
    /// The names without a value, in the order they first appear.
    pub(crate) missing: Vec<String>,
}

/// What stands in a text where a placeholder has no value.
pub(crate) fn missing_value_marker(name: &str) -> String {
    format!("[missing: {name}]")
}

/// What a lenient call returns for a key that does not exist.
pub(crate) fn missing_text_marker(key: &str) -> String {
    format!("[missing text: {key}]")
}

/// Whether `name` is a placeholder name: a lower-case ASCII letter, then lower-case letters,
/// digits and `_`.
fn is_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && characters.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl Template {
    /// Reads `source`. The error says what is wrong, for the person who wrote the text.
    pub(crate) fn parse(source: &str) -> Result<Self, String> {
        let mut segments = Vec::new();
        let mut literal = String::new();
        let mut characters = source.chars().peekable();
        while let Some(character) = characters.next() {
            match character {
                '{' if characters.peek() == Some(&'{') => {
                    characters.next();
                    literal.push('{');
                }
                '}' if characters.peek() == Some(&'}') => {
                    characters.next();
                    literal.push('}');
                }
                '{' => {
                    let mut name = String::new();
                    loop {
                        match characters.next() {
                            Some('}') => break,
                            Some(other) => name.push(other),
                            None => {
                                return Err(format!(
                                    "a placeholder is not closed: \"{{{name}\" has no \"}}\"; \
                                     write \"{{{{\" for a literal brace"
                                ));
                            }
                        }
                    }
                    if !is_name(&name) {
                        return Err(format!(
                            "\"{{{name}}}\" is not a placeholder: a name is lower-case letters, \
                             digits and \"_\", and starts with a letter"
                        ));
                    }
                    if !literal.is_empty() {
                        segments.push(Segment::Literal(std::mem::take(&mut literal)));
                    }
                    segments.push(Segment::Placeholder(name));
                }
                '}' => {
                    return Err(
                        "a closing brace has no opening brace; write \"}}\" for a literal brace"
                            .to_owned(),
                    );
                }
                other => literal.push(other),
            }
        }
        if !literal.is_empty() {
            segments.push(Segment::Literal(literal));
        }
        Ok(Self { segments })
    }

    /// The names of all placeholders.
    pub(crate) fn placeholders(&self) -> BTreeSet<String> {
        self.segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Placeholder(name) => Some(name.clone()),
                Segment::Literal(_) => None,
            })
            .collect()
    }

    /// The pseudo text of this text ([`crate::pseudo`]): the literal pieces get accents,
    /// the whole stands in brackets and grows by two fifths; placeholders stay as they are.
    pub(crate) fn pseudo(&self) -> Self {
        let mut length = 0;
        let mut segments = vec![Segment::Literal("[".to_owned())];
        for segment in &self.segments {
            segments.push(match segment {
                Segment::Literal(literal) => {
                    length += literal.chars().count();
                    Segment::Literal(crate::pseudo::accent(literal))
                }
                Segment::Placeholder(name) => {
                    length += name.chars().count();
                    Segment::Placeholder(name.clone())
                }
            });
        }
        segments.push(Segment::Literal(format!(
            "{}]",
            crate::pseudo::fill(length)
        )));
        Self { segments }
    }

    /// The text with every placeholder replaced by `value(name)`. A placeholder without a
    /// value becomes a visible marker and is reported in [`Rendered::missing`].
    pub(crate) fn render(&self, value: &dyn Fn(&str) -> Option<String>) -> Rendered {
        let mut text = String::new();
        let mut missing: Vec<String> = Vec::new();
        for segment in &self.segments {
            match segment {
                Segment::Literal(literal) => text.push_str(literal),
                Segment::Placeholder(name) => match value(name) {
                    Some(found) => text.push_str(&found),
                    None => {
                        text.push_str(&missing_value_marker(name));
                        if !missing.contains(name) {
                            missing.push(name.clone());
                        }
                    }
                },
            }
        }
        Rendered { text, missing }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(name: &str) -> Option<String> {
        match name {
            "node" => Some("head".to_owned()),
            "n" => Some("3".to_owned()),
            _ => None,
        }
    }

    #[test]
    fn literal_text_and_placeholders_alternate() {
        let template = Template::parse("a {node} b {n}").unwrap();
        assert_eq!(template.render(&given).text, "a head b 3");
        assert_eq!(
            template.placeholders().into_iter().collect::<Vec<_>>(),
            ["n", "node"]
        );
    }

    #[test]
    fn a_text_without_braces_is_one_literal() {
        let template = Template::parse("Hello — Grüße").unwrap();
        assert_eq!(template.render(&given).text, "Hello — Grüße");
        assert!(template.placeholders().is_empty());
    }

    #[test]
    fn doubled_braces_are_literal() {
        let template = Template::parse("{{x}} and {{ and }}").unwrap();
        assert_eq!(template.render(&given).text, "{x} and { and }");
        assert!(template.placeholders().is_empty());
    }

    #[test]
    fn a_missing_value_is_marked_and_reported_once() {
        let template = Template::parse("{a} {b} {a}").unwrap();
        let rendered = template.render(&given);
        assert_eq!(rendered.text, "[missing: a] [missing: b] [missing: a]");
        assert_eq!(rendered.missing, ["a", "b"]);
    }

    #[test]
    fn a_value_is_not_read_as_a_placeholder() {
        let template = Template::parse("{node}").unwrap();
        let rendered = template.render(&|_| Some("{n}".to_owned()));
        assert_eq!(rendered.text, "{n}");
    }

    #[test]
    fn broken_texts_are_refused_with_a_reason() {
        for broken in [
            "{", "{node", "}", "a}", "{}", "{Node}", "{1}", "{a b}", "{{a}", "{a}}",
        ] {
            assert!(Template::parse(broken).is_err(), "{broken}");
        }
    }
}
