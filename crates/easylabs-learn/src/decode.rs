//! The first stage of reading a file: TOML, schema version and form, plus the small helpers
//! that every later stage uses for messages.

use crate::{LearnError, SCHEMA_VERSION, named::first_list_for_fields};
use easylabs_ir::check_toml_levels;
use serde::{Serialize, de::DeserializeOwned};

/// How many characters of a refused name or a reader message are shown.
const SHOWN_CHARACTERS: usize = 120;

/// `text` with control characters replaced and cut to a readable length.
pub(crate) fn printable(text: &str) -> String {
    let mut shown: String = text
        .chars()
        .take(SHOWN_CHARACTERS)
        .map(|character| {
            if character.is_control() {
                '?'
            } else {
                character
            }
        })
        .collect();
    if text.chars().nth(SHOWN_CHARACTERS).is_some() {
        shown.push('…');
    }
    shown
}

/// "line L, column C: message" for an error of the TOML reader.
fn describe(text: &str, error: &toml::de::Error) -> String {
    let message = printable(error.message().trim());
    match error.span() {
        Some(span) => {
            let before = text.get(..span.start).unwrap_or(text);
            let line = before.matches('\n').count() + 1;
            let column = before
                .rsplit('\n')
                .next()
                .map_or(0, |rest| rest.chars().count())
                + 1;
            format!("line {line}, column {column}: {message}")
        }
        None => message,
    }
}

/// Parses `text` as TOML, checks its schema version, and decodes it as a `T` whose
/// structures are all written with named fields.
pub(crate) fn decode<T: DeserializeOwned + Serialize>(
    source: &str,
    text: &str,
) -> Result<T, LearnError> {
    check_toml_levels(text).map_err(|error| LearnError::Syntax {
        file: source.to_owned(),
        detail: error.to_string(),
    })?;
    let table: toml::Table = toml::from_str(text).map_err(|error| LearnError::Syntax {
        file: source.to_owned(),
        detail: describe(text, &error),
    })?;
    let not_this = |detail: String| LearnError::NotThisFormat {
        file: source.to_owned(),
        detail,
    };
    match table.get("schema_version") {
        None => return Err(not_this("the field schema_version is missing".to_owned())),
        Some(toml::Value::Integer(found)) if *found == i64::from(SCHEMA_VERSION) => {}
        Some(toml::Value::Integer(found)) => {
            return Err(LearnError::UnsupportedVersion {
                file: source.to_owned(),
                found: *found,
                supported: SCHEMA_VERSION,
            });
        }
        Some(_) => return Err(not_this("schema_version is not a whole number".to_owned())),
    }
    let typed: T = toml::from_str(text).map_err(|error| not_this(describe(text, &error)))?;
    let written = serde_json::to_value(&table).map_err(|error| not_this(error.to_string()))?;
    let read = serde_json::to_value(&typed).map_err(|error| not_this(error.to_string()))?;
    match first_list_for_fields(&written, &read) {
        Some(place) => Err(not_this(format!(
            "{place} is a list, expected named fields"
        ))),
        None => Ok(typed),
    }
}

/// Whether `code` has the form `EL-<CRATE>-<NNN>`.
pub(crate) fn is_code(code: &str) -> bool {
    let mut pieces = code.split('-');
    let (Some("EL"), Some(origin), Some(number), None) =
        (pieces.next(), pieces.next(), pieces.next(), pieces.next())
    else {
        return false;
    };
    !origin.is_empty()
        && origin
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        && number.len() == 3
        && number.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_message_shows_line_and_column() {
        let error = toml::from_str::<toml::Table>("a = 1\nb = = 2").expect_err("broken");
        let text = describe("a = 1\nb = = 2", &error);
        assert!(text.starts_with("line 2, column"), "{text}");
    }

    #[test]
    fn error_codes_have_the_common_form() {
        assert!(is_code("EL-API-121"));
        assert!(is_code("EL-LEARN-001"));
        for bad in [
            "EL-API-12",
            "API-121",
            "EL-api-121",
            "EL--121",
            "EL-API-121-1",
        ] {
            assert!(!is_code(bad), "{bad}");
        }
    }

    #[test]
    fn printable_text_is_cut_and_has_no_control_characters() {
        assert_eq!(printable("a\u{1}b"), "a?b");
        assert_eq!(
            printable(&"x".repeat(500)).chars().count(),
            SHOWN_CHARACTERS + 1
        );
    }
}
