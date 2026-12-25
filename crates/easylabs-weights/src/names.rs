//! The rules for tensor names and metadata keys, the same for reading and writing.

use crate::{WeightsError, error::preview};

/// The key of the header that holds the free text metadata instead of a tensor.
pub(crate) const METADATA_KEY: &str = "__metadata__";

/// Refuses a tensor name or metadata key longer than `max_bytes`.
pub(crate) fn check_length(name: &str, max_bytes: usize) -> Result<(), WeightsError> {
    if name.len() > max_bytes {
        Err(WeightsError::NameTooLong {
            name: preview(name),
            bytes: name.len(),
            limit: max_bytes,
        })
    } else {
        Ok(())
    }
}

/// Refuses a tensor name that is empty, holds a control character or is the metadata key.
///
/// The format itself allows any text. Control characters are refused here because names
/// are shown to people and written into logs, where they could hide or fake text.
pub(crate) fn check_tensor_name(name: &str) -> Result<(), WeightsError> {
    let reason = if name.is_empty() {
        Some("it is empty")
    } else if name.chars().any(char::is_control) {
        Some("it contains a control character")
    } else if name == METADATA_KEY {
        Some("it is the key of the metadata")
    } else {
        None
    };
    match reason {
        Some(reason) => Err(WeightsError::InvalidName {
            name: preview(name),
            reason,
        }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{check_length, check_tensor_name};

    #[test]
    fn names_follow_the_rules() {
        assert!(check_tensor_name("model.layers.0.mlp.up_proj.weight").is_ok());
        assert!(check_tensor_name("ä ü").is_ok());
        for bad in ["", "a\u{0}b", "a\u{7f}", "x\u{85}", "__metadata__"] {
            assert_eq!(check_tensor_name(bad).unwrap_err().code(), "EL-WEIGHTS-013");
        }
        assert!(check_length("abc", 3).is_ok());
        assert_eq!(
            check_length("abcd", 3).unwrap_err().code(),
            "EL-WEIGHTS-012"
        );
    }
}
