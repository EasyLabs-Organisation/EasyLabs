//! What the entries of a dataset have to hold, and the check of one line against it.

use crate::{
    DataError, Entry, EntryContent, EntryProblem,
    keys::{self, Key},
    lines::Line,
};
use easylabs_ir::{DatasetFormat, JsonLimits};
use serde_json::{Map, Value};
use std::{collections::HashMap, fmt};

/// The fields of a preference pair, in the order they are checked.
pub const PREFERENCE_FIELDS: [&str; 3] = ["prompt", "chosen", "rejected"];

/// What the entries of a dataset have to hold, beyond being UTF-8 text (both formats) and
/// one JSON object per line (JSON Lines).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// Nothing more.
    Any,
    /// JSON objects with these fields. Only for JSON Lines.
    Fields(FieldRules),
    /// Preference pairs: exactly the text fields `prompt`, `chosen` and `rejected`, none of
    /// them blank, the two answers different, and no pair that prefers the other answer of
    /// an earlier pair with the same prompt. Only for JSON Lines.
    Preferences,
}

impl Content {
    /// The rules as a short text that is the same for the same rules: `any`, `preferences`,
    /// or `fields:` followed by the SHA-256 checksum of the field rules in the order of
    /// their names. A reader state keeps it, so that a run resumes only under the rules it
    /// was read with.
    pub fn fingerprint(&self) -> String {
        match self {
            Self::Any => "any".to_owned(),
            Self::Preferences => "preferences".to_owned(),
            Self::Fields(rules) => {
                let mut fields: Vec<&FieldRule> = rules.fields.iter().collect();
                fields.sort_by(|one, other| one.name.cmp(&other.name));
                let fields: Vec<Value> = fields
                    .iter()
                    .map(|rule| {
                        let kind = match rule.kind {
                            FieldKind::Text => "text",
                            FieldKind::Number => "number",
                            FieldKind::Boolean => "boolean",
                            FieldKind::Any => "any",
                        };
                        Value::from(vec![
                            Value::from(rule.name.as_str()),
                            Value::from(kind),
                            Value::from(rule.required),
                        ])
                    })
                    .collect();
                let others = match rules.others {
                    OtherFields::Allow => "allow",
                    OtherFields::Refuse => "refuse",
                };
                let canonical = Value::from(vec![Value::from(fields), Value::from(others)]);
                format!(
                    "fields:{}",
                    easylabs_ir::fingerprint(canonical.to_string().as_bytes())
                )
            }
        }
    }
}

/// The fields a JSON object has to have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRules {
    /// The fields the rules know, each named once.
    pub fields: Vec<FieldRule>,
    /// What happens to a field the rules do not name.
    pub others: OtherFields,
}

/// One field of a JSON object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRule {
    /// The name of the field.
    pub name: String,
    /// The kind of value it holds.
    pub kind: FieldKind,
    /// Whether every object has to have it.
    pub required: bool,
}

/// The kind of value a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// A JSON string.
    Text,
    /// A JSON number.
    Number,
    /// `true` or `false`.
    Boolean,
    /// Any JSON value.
    Any,
}

impl fmt::Display for FieldKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Text => "text",
            Self::Number => "a number",
            Self::Boolean => "true or false",
            Self::Any => "a value",
        })
    }
}

impl FieldKind {
    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Text => value.is_string(),
            Self::Number => value.is_number(),
            Self::Boolean => value.is_boolean(),
            Self::Any => true,
        }
    }
}

/// What happens to a field the rules do not name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtherFields {
    /// It may be there.
    Allow,
    /// It is a problem.
    Refuse,
}

/// The byte order mark, which some editors put at the start of a UTF-8 file.
const BYTE_ORDER_MARK: &[u8] = b"\xEF\xBB\xBF";

/// Checks the lines of one file against a [`Content`] and turns them into entries.
///
/// The check of preference pairs remembers every pair it has seen, a 16-byte key and its
/// line in a hash table, to find contradictions.
pub(crate) struct EntryChecker<'a> {
    format: DatasetFormat,
    content: &'a Content,
    json: JsonLimits,
    pairs: HashMap<Key, u64>,
}

impl<'a> EntryChecker<'a> {
    /// A checker for a file of `format` whose entries have to hold `content`, on lines of at
    /// most `max_line_bytes` bytes: a JSON object may take the whole line.
    pub(crate) fn new(
        format: DatasetFormat,
        content: &'a Content,
        max_line_bytes: u64,
    ) -> Result<Self, DataError> {
        if format == DatasetFormat::Text && *content != Content::Any {
            return Err(DataError::request(
                "content",
                "field rules and preference pairs apply to JSON Lines only",
            ));
        }
        if let Content::Fields(rules) = content {
            let mut names: Vec<&str> = rules.fields.iter().map(|rule| rule.name.as_str()).collect();
            names.sort_unstable();
            if let Some(pair) = names.windows(2).find(|pair| pair.first() == pair.get(1)) {
                let name = pair.first().copied().unwrap_or_default();
                return Err(DataError::request(
                    "content",
                    format!("the field \"{name}\" has more than one rule"),
                ));
            }
        }
        Ok(Self {
            format,
            content,
            json: JsonLimits {
                max_bytes: usize::try_from(max_line_bytes).unwrap_or(usize::MAX),
            },
            pairs: HashMap::new(),
        })
    }

    /// The entry on `line`, or what is wrong with it. A byte order mark at the start of the
    /// file is refused in both formats: it is no text, and it would otherwise be taken into
    /// the first entry without anyone seeing it.
    pub(crate) fn entry(&mut self, line: &Line<'_>) -> Result<Entry, EntryProblem> {
        if line.number == 1 && line.content.starts_with(BYTE_ORDER_MARK) {
            return Err(EntryProblem::ByteOrderMark);
        }
        let (content, exact) = match self.format {
            DatasetFormat::Text => (EntryContent::Text(plain_text(line.content)?), None),
            DatasetFormat::JsonLines => {
                let object = self.object(line)?;
                (EntryContent::Json(object), exact_object(line.content))
            }
        };
        Ok(Entry {
            line: line.number,
            content,
            exact,
        })
    }

    fn object(&mut self, line: &Line<'_>) -> Result<Map<String, Value>, EntryProblem> {
        let text = utf8(line.content)?;
        if text.trim().is_empty() {
            return Err(EntryProblem::EmptyLine);
        }
        let value = easylabs_ir::parse_limited(text.as_bytes(), &self.json).map_err(|error| {
            EntryProblem::Json {
                detail: error.to_string(),
            }
        })?;
        let Value::Object(object) = value else {
            return Err(EntryProblem::NotAnObject);
        };
        match self.content {
            Content::Any => {}
            Content::Fields(rules) => check_fields(&object, rules)?,
            Content::Preferences => self.check_pair(&object, line.number)?,
        }
        Ok(object)
    }

    fn check_pair(&mut self, object: &Map<String, Value>, line: u64) -> Result<(), EntryProblem> {
        let rules = preference_rules();
        check_fields(object, &rules)?;
        let mut texts = [""; 3];
        for (slot, field) in texts.iter_mut().zip(PREFERENCE_FIELDS) {
            let text = object
                .get(field)
                .and_then(Value::as_str)
                .unwrap_or_default();
            if text.trim().is_empty() {
                return Err(EntryProblem::EmptyField {
                    field: field.to_owned(),
                });
            }
            *slot = text;
        }
        let [prompt, chosen, rejected] = texts.map(keys::text_key);
        if chosen == rejected {
            return Err(EntryProblem::SameAnswers);
        }
        let opposite = keys::combined_key(&[prompt, rejected, chosen]);
        if let Some(earlier_line) = self.pairs.get(&opposite) {
            return Err(EntryProblem::Contradiction {
                earlier_line: *earlier_line,
            });
        }
        self.pairs
            .entry(keys::combined_key(&[prompt, chosen, rejected]))
            .or_insert(line);
        Ok(())
    }
}

/// The rules of a preference pair as field rules.
pub(crate) fn preference_rules() -> FieldRules {
    FieldRules {
        fields: PREFERENCE_FIELDS
            .iter()
            .map(|name| FieldRule {
                name: (*name).to_owned(),
                kind: FieldKind::Text,
                required: true,
            })
            .collect(),
        others: OtherFields::Refuse,
    }
}

/// The object on a line that passed the check, with every number as it is written, or `None`
/// if the JSON reader rounded none.
fn exact_object(line: &[u8]) -> Option<Box<Map<String, Value>>> {
    let text = keys::with_exact_numbers(std::str::from_utf8(line).ok()?)?;
    serde_json::from_str(&text).ok().map(Box::new)
}

/// `bytes` as text, or the column of the first byte that is not UTF-8.
fn utf8(bytes: &[u8]) -> Result<&str, EntryProblem> {
    std::str::from_utf8(bytes).map_err(|error| EntryProblem::NotUtf8 {
        column: error.valid_up_to() as u64 + 1,
    })
}

/// `bytes`, a line of a text file, as text without a zero character. In JSON Lines the JSON
/// reader refuses one that is not written as an escape.
fn plain_text(bytes: &[u8]) -> Result<String, EntryProblem> {
    let text = utf8(bytes)?;
    match text.find('\0') {
        Some(at) => Err(EntryProblem::ZeroCharacter {
            column: at as u64 + 1,
        }),
        None => Ok(text.to_owned()),
    }
}

/// Checks `object` against `rules`: missing fields first, then unknown fields, then kinds.
fn check_fields(object: &Map<String, Value>, rules: &FieldRules) -> Result<(), EntryProblem> {
    for rule in &rules.fields {
        if rule.required && !object.contains_key(&rule.name) {
            return Err(EntryProblem::MissingField {
                field: rule.name.clone(),
            });
        }
    }
    if rules.others == OtherFields::Refuse
        && let Some(name) = object
            .keys()
            .find(|name| !rules.fields.iter().any(|rule| &rule.name == *name))
    {
        return Err(EntryProblem::UnknownField {
            field: name.clone(),
        });
    }
    for rule in &rules.fields {
        if let Some(value) = object.get(&rule.name)
            && !rule.kind.accepts(value)
        {
            return Err(EntryProblem::FieldType {
                field: rule.name.clone(),
                expected: rule.kind,
            });
        }
    }
    Ok(())
}
