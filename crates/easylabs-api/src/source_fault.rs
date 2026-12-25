//! What is wrong in the source of a block, as data.

use std::collections::BTreeMap;

/// What is wrong in the source of a block, as data: the code that says what it is, and the
/// values its explanation names. The message of an error is one English sentence; a user
/// interface explains the code instead, in the language of the person.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SourceFault {
    /// The stable code of whoever found it, for example `EL-FORMULA-008`.
    pub code: String,
    /// The values by the name they have in the explanation of the code, for example `name`
    /// for a name that is not known.
    pub values: BTreeMap<String, String>,
}

impl SourceFault {
    /// The fault `code` without values.
    pub fn new(code: &str) -> Self {
        Self {
            code: code.to_owned(),
            values: BTreeMap::new(),
        }
    }

    /// The same fault with `value` under `name`.
    #[must_use]
    pub fn with(mut self, name: &str, value: impl ToString) -> Self {
        self.values.insert(name.to_owned(), value.to_string());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_found_by_its_name_as_text() {
        let fault = SourceFault::new("EL-FORMULA-010")
            .with("function", "relu")
            .with("found", 2);
        assert_eq!(fault.code, "EL-FORMULA-010");
        assert_eq!(fault.values["function"], "relu");
        assert_eq!(fault.values["found"], "2");
    }
}
