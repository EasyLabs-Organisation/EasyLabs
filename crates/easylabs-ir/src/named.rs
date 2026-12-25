//! Typed decoding that insists on named fields.
//!
//! A structure with derived decoding also accepts a list and takes its fields by position,
//! so `["std.adamw", {}]` would pass for `{"id": "std.adamw", "params": {}}`. No file format
//! of EasyLabs is written that way, and a reader that accepts it hides mistakes.

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

/// Decodes `value` as a `T` and refuses it if a structure was written as a list.
///
/// The error is a sentence fragment that says what was found.
pub(crate) fn decode_named<T: DeserializeOwned + Serialize>(value: &Value) -> Result<T, String> {
    let typed = T::deserialize(value).map_err(|error| error.to_string())?;
    let rewritten = serde_json::to_value(&typed).map_err(|error| error.to_string())?;
    match positional_place(value, &rewritten, "") {
        Some(place) if place.is_empty() => {
            Err("the file is a list, expected named fields".to_owned())
        }
        Some(place) => Err(format!("{place} is a list, expected named fields")),
        None => Ok(typed),
    }
}

/// The first place where `original` holds a list and the typed value, written back as
/// `rewritten`, holds named fields.
fn positional_place(original: &Value, rewritten: &Value, place: &str) -> Option<String> {
    match (original, rewritten) {
        (Value::Array(_), Value::Object(_)) => Some(place.to_owned()),
        (Value::Object(original), Value::Object(rewritten)) => {
            rewritten.iter().find_map(|(key, rewritten)| {
                let inner = if place.is_empty() {
                    key.clone()
                } else {
                    format!("{place}.{key}")
                };
                positional_place(original.get(key)?, rewritten, &inner)
            })
        }
        (Value::Array(original), Value::Array(rewritten)) => original
            .iter()
            .zip(rewritten)
            .enumerate()
            .find_map(|(index, (original, rewritten))| {
                positional_place(original, rewritten, &format!("{place}[{index}]"))
            }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::decode_named;
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Inner {
        left: u8,
        right: u8,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Outer {
        items: Vec<Inner>,
        pair: (u8, u8),
    }

    #[test]
    fn named_fields_are_accepted_and_real_lists_stay_lists() {
        let value = json!({"items": [{"left": 1, "right": 2}], "pair": [3, 4]});
        let outer: Outer = decode_named(&value).unwrap();
        assert_eq!(outer.items, [Inner { left: 1, right: 2 }]);
        assert_eq!(outer.pair, (3, 4));
    }

    #[test]
    fn a_structure_written_as_a_list_is_refused_with_its_place() {
        let nested = json!({"items": [{"left": 1, "right": 2}, [5, 6]], "pair": [3, 4]});
        let error = decode_named::<Outer>(&nested).unwrap_err();
        assert_eq!(error, "items[1] is a list, expected named fields");

        let whole = json!([[], [3, 4]]);
        let error = decode_named::<Outer>(&whole).unwrap_err();
        assert_eq!(error, "the file is a list, expected named fields");
    }
}
