//! Which form of a text a number takes.

use crate::Language;

/// The forms a text can have for a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// Exactly one: "1 step", "1 Schritt".
    One,
    /// Every other number, zero included: "0 steps", "2 Schritte".
    Other,
}

impl Form {
    /// The form of `count` in `language`.
    ///
    /// English and German both use the singular for 1 only. The `match` names every
    /// language, so a new language has to state its own rule here.
    pub(crate) fn of(language: Language, count: u64) -> Self {
        match language {
            Language::En | Language::De => {
                if count == 1 {
                    Self::One
                } else {
                    Self::Other
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LANGUAGES;

    #[test]
    fn one_is_singular_and_everything_else_is_plural() {
        for language in LANGUAGES {
            assert_eq!(Form::of(language, 1), Form::One);
            for count in [0, 2, 3, 11, 21, 100, 101, u64::MAX] {
                assert_eq!(Form::of(language, count), Form::Other, "{count}");
            }
        }
    }
}
