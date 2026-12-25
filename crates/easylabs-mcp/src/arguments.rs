//! The arguments of a tool call: fixed, typed fields, checked before a command sees them.

use crate::{
    error::{ArgumentError, shorten},
    settings::{Disclosure, Settings},
};
use easylabs_api::{ArgumentKind, CommandSpec};
use easylabs_ir::check_relative_path;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// A path inside the project folder that has passed the text rules of the path check. It
/// is only text: whether it leads to anything a tool may read, [`crate::Project`] decides
/// as the tool reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectPath {
    relative: String,
}

impl ProjectPath {
    /// The path as the client wrote it, inside the project and with `/`.
    pub fn relative(&self) -> &str {
        &self.relative
    }
}

/// The value of one argument.
#[derive(Debug, Clone, PartialEq)]
pub enum ArgumentValue {
    /// Text within the text limit.
    Text(String),
    /// A whole number that is not negative.
    Count(u64),
    /// A finite number.
    Number(f64),
    /// A checked path inside the project folder.
    Path(ProjectPath),
    /// A switch.
    Switch(bool),
}

/// The checked arguments of one call, under their names.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arguments {
    values: BTreeMap<String, ArgumentValue>,
}

impl Arguments {
    /// The value of the argument `name`, if it was given.
    pub fn get(&self, name: &str) -> Option<&ArgumentValue> {
        self.values.get(name)
    }

    /// The text argument `name`, if it was given.
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.values.get(name) {
            Some(ArgumentValue::Text(text)) => Some(text),
            _ => None,
        }
    }

    /// The count argument `name`, if it was given.
    pub fn count(&self, name: &str) -> Option<u64> {
        match self.values.get(name) {
            Some(ArgumentValue::Count(count)) => Some(*count),
            _ => None,
        }
    }

    /// The number argument `name`, if it was given.
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.values.get(name) {
            Some(ArgumentValue::Number(number)) => Some(*number),
            _ => None,
        }
    }

    /// The path argument `name`, if it was given.
    pub fn path(&self, name: &str) -> Option<&ProjectPath> {
        match self.values.get(name) {
            Some(ArgumentValue::Path(path)) => Some(path),
            _ => None,
        }
    }

    /// Whether the switch `name` is on. An absent switch is off.
    pub fn switch(&self, name: &str) -> bool {
        matches!(self.values.get(name), Some(ArgumentValue::Switch(true)))
    }

    /// Every given argument, ordered by name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ArgumentValue)> {
        self.values
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }
}

/// Whether a part of the path `relative` starts with `.`.
pub(crate) fn is_hidden(relative: &str) -> bool {
    relative.split('/').any(|part| part.starts_with('.'))
}

/// Checks the raw `arguments` of a call against the arguments of `spec`.
///
/// Refused are: a value that is not an object, a name the command does not have, a
/// missing required argument, a value of the wrong kind, text over the text limit, a
/// hidden path while hidden paths are not released, and a path that the text rules of
/// `easylabs-ir` refuse. A missing `arguments` counts as an empty object. Nothing is
/// looked up on disk here, so a refusal tells nothing about the project.
pub(crate) fn check_arguments(
    spec: &CommandSpec,
    arguments: Option<&Value>,
    settings: &Settings,
) -> Result<Arguments, ArgumentError> {
    let empty = Map::new();
    let given = match arguments {
        None => &empty,
        Some(Value::Object(map)) => map,
        Some(_) => return Err(ArgumentError::NotAnObject),
    };
    if let Some(unknown) = given.keys().find(|name| {
        !spec
            .arguments
            .iter()
            .any(|argument| &argument.name == *name)
    }) {
        return Err(ArgumentError::UnknownField {
            name: shorten(unknown),
        });
    }
    let mut values = BTreeMap::new();
    for argument in &spec.arguments {
        let name = &argument.name;
        let Some(raw) = given.get(name) else {
            if argument.required {
                return Err(ArgumentError::Missing { name: name.clone() });
            }
            continue;
        };
        let wrong = |expected: &'static str| ArgumentError::WrongType {
            name: name.clone(),
            expected,
        };
        let value = match argument.kind {
            ArgumentKind::Text | ArgumentKind::Input => {
                let text = raw.as_str().ok_or_else(|| wrong("text"))?;
                if text.len() > settings.limits.max_text_bytes {
                    return Err(ArgumentError::TextTooLong {
                        name: name.clone(),
                        limit: settings.limits.max_text_bytes,
                    });
                }
                ArgumentValue::Text(text.to_owned())
            }
            ArgumentKind::Count => ArgumentValue::Count(
                raw.as_u64()
                    .ok_or_else(|| wrong("a whole number of 0 or more"))?,
            ),
            ArgumentKind::Number => {
                // JSON has no number that is not finite, but one may be too large for 64 bits.
                let number = raw.as_f64().filter(|number| number.is_finite());
                ArgumentValue::Number(number.ok_or_else(|| wrong("a number"))?)
            }
            ArgumentKind::Switch => {
                ArgumentValue::Switch(raw.as_bool().ok_or_else(|| wrong("true or false"))?)
            }
            ArgumentKind::Path => {
                let relative = raw
                    .as_str()
                    .ok_or_else(|| wrong("a path written as text"))?;
                let refuse = |source| ArgumentError::Path {
                    name: name.clone(),
                    source: Box::new(source),
                };
                check_relative_path(relative, settings.limits.max_path_bytes).map_err(refuse)?;
                if is_hidden(relative) && !settings.is_released(Disclosure::HiddenPaths) {
                    return Err(ArgumentError::HiddenPath { name: name.clone() });
                }
                ArgumentValue::Path(ProjectPath {
                    relative: relative.to_owned(),
                })
            }
        };
        values.insert(name.clone(), value);
    }
    Ok(Arguments { values })
}

/// The JSON Schema of the arguments of `spec`: an object with one typed property per
/// argument, the required ones listed, and no other property allowed.
pub(crate) fn input_schema(spec: &CommandSpec) -> Value {
    let mut properties = Map::new();
    for argument in &spec.arguments {
        let property = match argument.kind {
            ArgumentKind::Text | ArgumentKind::Input => {
                json!({"type": "string", "description": argument.summary})
            }
            ArgumentKind::Count => {
                json!({"type": "integer", "minimum": 0, "description": argument.summary})
            }
            ArgumentKind::Number => json!({"type": "number", "description": argument.summary}),
            ArgumentKind::Switch => json!({"type": "boolean", "description": argument.summary}),
            ArgumentKind::Path => json!({
                "type": "string",
                "description": format!(
                    "{} A path inside the project folder, written with \"/\".",
                    argument.summary
                ),
            }),
        };
        properties.insert(argument.name.clone(), property);
    }
    let required: Vec<&str> = spec
        .arguments
        .iter()
        .filter(|argument| argument.required)
        .map(|argument| argument.name.as_str())
        .collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Limits, ServerIdentity};
    use easylabs_api::{ArgumentSpec, CommandLevel};
    use std::collections::BTreeSet;

    fn settings() -> Settings {
        Settings {
            identity: ServerIdentity {
                name: "test".to_owned(),
                version: "1".to_owned(),
                title: None,
            },
            limits: Limits {
                max_line_bytes: 4_096,
                max_depth: 8,
                max_id_bytes: 64,
                max_messages: 8,
                max_tool_calls: 8,
                max_response_bytes: 4_096,
                max_path_bytes: 64,
                max_text_bytes: 8,
                max_file_bytes: 64,
                max_proposal_bytes: 64,
                max_proposal_targets: 1,
                max_proposals_listed: 1,
                max_stored_proposals: 1,
                max_stored_proposal_bytes: 64,
                max_audit_entries: 1,
                max_folder_entries: 1,
            },
            released: BTreeSet::new(),
            areas: BTreeMap::new(),
            proposal_folder: "proposals".to_owned(),
            instructions: None,
        }
    }

    #[test]
    fn a_number_and_an_input_are_checked_and_described_by_their_types() {
        let argument = |name: &str, kind: ArgumentKind| ArgumentSpec {
            name: name.to_owned(),
            kind,
            required: true,
            summary: format!("The {name}."),
        };
        let spec = CommandSpec {
            id: "try".to_owned(),
            level: CommandLevel::Read,
            title: "Try".to_owned(),
            summary: "Tries.".to_owned(),
            arguments: vec![
                argument("temperature", ArgumentKind::Number),
                argument("input", ArgumentKind::Input),
            ],
        };
        let settings = settings();
        let check = |given: Value| check_arguments(&spec, Some(&given), &settings);
        let read = check(json!({"temperature": 0.5, "input": "The cat"})).unwrap();
        assert_eq!(read.number("temperature"), Some(0.5));
        assert_eq!(read.text("input"), Some("The cat"));
        let whole = check(json!({"temperature": 1, "input": ""})).unwrap();
        assert_eq!(whole.number("temperature"), Some(1.0));
        assert!(matches!(
            check(json!({"temperature": "0.5", "input": "a"})),
            Err(ArgumentError::WrongType { .. })
        ));
        assert!(matches!(
            check(json!({"temperature": 0.5, "input": "longer than allowed"})),
            Err(ArgumentError::TextTooLong { .. })
        ));
        let schema = input_schema(&spec);
        assert_eq!(schema["properties"]["temperature"]["type"], "number");
        assert_eq!(schema["properties"]["input"]["type"], "string");
    }

    #[test]
    fn hidden_paths_are_found_in_every_part() {
        assert!(is_hidden(".env"));
        assert!(is_hidden("data/.git/config"));
        assert!(!is_hidden("data/train.jsonl"));
        assert!(!is_hidden("graph.v2.json"));
    }
}
