//! Finding a structure that was written as a list.
//!
//! A structure with derived decoding also accepts a list and takes its fields by position,
//! so `title = ["Goal", "Ziel"]` would pass for `[title] en = "Goal" de = "Ziel"`. No file
//! of this crate is written that way, and accepting it could swap languages unnoticed.

use serde_json::Value;

/// The first place where `written` (the file as it was parsed) holds a list and `read` (the
/// decoded value, written back) holds named fields. `None` if there is no such place; an
/// empty string if the whole file is such a list.
pub(crate) fn first_list_for_fields(written: &Value, read: &Value) -> Option<String> {
    walk(written, read, "")
}

fn walk(written: &Value, read: &Value, place: &str) -> Option<String> {
    match (written, read) {
        (Value::Array(_), Value::Object(_)) => Some(if place.is_empty() {
            "the file".to_owned()
        } else {
            place.to_owned()
        }),
        (Value::Object(written), Value::Object(read)) => read.iter().find_map(|(key, inner)| {
            let next = if place.is_empty() {
                key.clone()
            } else {
                format!("{place}.{key}")
            };
            walk(written.get(key)?, inner, &next)
        }),
        (Value::Array(written), Value::Array(read)) => written
            .iter()
            .zip(read)
            .enumerate()
            .find_map(|(index, (written, read))| walk(written, read, &format!("{place}[{index}]"))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::first_list_for_fields;
    use serde_json::json;

    #[test]
    fn a_list_where_fields_are_expected_is_found_with_its_place() {
        let written = json!({"steps": [{"text": ["a", "b"]}]});
        let read = json!({"steps": [{"text": {"en": "a", "de": "b"}}]});
        assert_eq!(
            first_list_for_fields(&written, &read).as_deref(),
            Some("steps[0].text")
        );
        let same = json!({"steps": [{"text": {"en": "a", "de": "b"}}]});
        assert_eq!(first_list_for_fields(&same, &read), None);
    }
}
