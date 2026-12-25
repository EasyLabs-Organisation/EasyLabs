//! The names of the files of a media dataset and their labels.
//!
//! A file keeps the name it has below the source folder, written with `/`, for example
//! `cats/001.png`. That name is shown to people and may hold spaces and letters of any
//! script, under the rules for paths a person writes
//! ([`easylabs_ir::check_relative_path`]: no `..`, nothing absolute, no drive, network
//! share or data stream, no device name of Windows, no short 8.3 name, no control
//! character). On top of them a name may hold no character that looks like another one or
//! like nothing at all: no invisible or direction-changing character, no white space but the
//! plain space, no combining mark, no character of a private use area. Such characters can
//! make `photo.png` and `photo<U+200B>.png`, or `gnp.exe` written backwards, look like
//! something they are not. A name is never used as a path on disk: the copy of a file gets a
//! number as its name ([`super::manifest::media_file`]).

use crate::MediaLimits;
use easylabs_ir::check_relative_path;

/// Why a name cannot name a file of a media dataset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NameFault {
    /// It is longer than the limit.
    TooLong {
        /// The limit in bytes.
        limit: usize,
    },
    /// It breaks the rules for paths.
    Invalid {
        /// Which rule.
        reason: String,
    },
    /// It holds a character that looks like another one or like nothing.
    Deceptive {
        /// The character, written `U+XXXX`.
        character: String,
    },
}

/// Whether `character` looks like another character or like nothing at all, or changes the
/// direction of the text around it.
pub(crate) fn is_deceptive(character: char) -> bool {
    let listed = matches!(
        character,
        // Invisible, joining, direction marks and overrides, separators of lines and
        // paragraphs, word joiners and invisible operators, byte order mark.
        '\u{00A0}'
            | '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180E}'
            | '\u{2000}'..='\u{200F}'
            | '\u{2028}'..='\u{202F}'
            | '\u{205F}'..='\u{206F}'
            | '\u{2800}'
            | '\u{3000}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFD}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
            // Private use areas: they show differently on every machine.
            | '\u{E000}'..='\u{F8FF}'
            | '\u{F0000}'..='\u{10FFFF}'
            // Combining marks that change the letter before them; a name with them can
            // look like a name written with a single precomposed letter.
            | '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}'
    );
    listed || character.is_control() || (character.is_whitespace() && character != ' ')
}

/// `character` as `U+XXXX`.
pub(crate) fn code_point(character: char) -> String {
    format!("U+{:04X}", u32::from(character))
}

/// `name` as a message may show it: every control or deceptive character written as
/// `<U+XXXX>`, so that a message never hides or reverses what it names.
pub(crate) fn printable(name: &str) -> String {
    name.chars()
        .map(|character| {
            if is_deceptive(character) {
                format!("<{}>", code_point(character))
            } else {
                character.to_string()
            }
        })
        .collect()
}

/// Checks that `name`, written with `/`, can name a file or folder of a media dataset under
/// `limits` (see the rules at the top of this module).
pub(crate) fn check_media_name(name: &str, limits: &MediaLimits) -> Result<(), NameFault> {
    if name.len() > limits.max_name_bytes {
        return Err(NameFault::TooLong {
            limit: limits.max_name_bytes,
        });
    }
    if let Some(character) = name
        .chars()
        .find(|character| !character.is_control() && is_deceptive(*character))
    {
        return Err(NameFault::Deceptive {
            character: code_point(character),
        });
    }
    if name.split('/').any(|part| part.starts_with(' ')) {
        return Err(NameFault::Invalid {
            reason: "a part starts with a space".to_owned(),
        });
    }
    check_relative_path(name, limits.max_name_bytes).map_err(|error| match error {
        easylabs_ir::PathError::Invalid { reason, .. } => NameFault::Invalid { reason },
        other => NameFault::Invalid {
            reason: other.to_string(),
        },
    })
}

/// Checks that `label` can be the label of a file under `limits`: not empty, at most
/// `max_label_bytes`, no space at either end, no control or deceptive character.
pub(crate) fn check_label(label: &str, limits: &MediaLimits) -> Result<(), String> {
    if label.is_empty() {
        return Err("it is empty".to_owned());
    }
    if label.len() > limits.max_label_bytes {
        return Err(format!(
            "it is longer than {} bytes",
            limits.max_label_bytes
        ));
    }
    if label.trim() != label {
        return Err("it starts or ends with a space".to_owned());
    }
    if let Some(character) = label.chars().find(|character| is_deceptive(*character)) {
        return Err(format!(
            "it holds the character {}, which looks like another one or like nothing",
            code_point(character)
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> MediaLimits {
        MediaLimits {
            max_files: 8,
            max_file_bytes: 1 << 20,
            max_total_bytes: 1 << 24,
            max_name_bytes: 64,
            max_label_bytes: 16,
            max_depth: 4,
            max_source_entries: 64,
        }
    }

    #[test]
    fn names_that_leave_the_folder_or_name_something_else_are_refused() {
        for name in [
            "../x.png",
            "a/../x.png",
            "./x.png",
            "/x.png",
            "//server/share/x.png",
            "C:x.png",
            "C:/x.png",
            "a\\x.png",
            "a/x.png:stream",
            "x.png::$DATA",
            "CON.png",
            "nul .png",
            "a/COM1.jpg",
            "LPT¹.png",
            "x.png.",
            "x.png ",
            "a//b.png",
            "PROGRA~1.png",
            "a<b.png",
            "a|b.png",
            "a?.png",
            "a*.png",
            "\"a\".png",
            "",
        ] {
            assert!(
                matches!(
                    check_media_name(name, &limits()),
                    Err(NameFault::Invalid { .. })
                ),
                "{name:?}: {:?}",
                check_media_name(name, &limits())
            );
        }
    }

    #[test]
    fn control_and_deceptive_characters_are_refused() {
        for (name, character) in [
            ("photo\u{202E}gnp.exe", "U+202E"),
            ("photo\u{200B}.png", "U+200B"),
            ("photo\u{FEFF}.png", "U+FEFF"),
            ("photo\u{00A0}one.png", "U+00A0"),
            ("photo\u{2028}.png", "U+2028"),
            ("cafe\u{0301}.png", "U+0301"),
            ("tag\u{E0041}.png", "U+E0041"),
            ("private\u{E000}.png", "U+E000"),
            ("photo\u{3000}one.png", "U+3000"),
        ] {
            assert_eq!(
                check_media_name(name, &limits()),
                Err(NameFault::Deceptive {
                    character: character.to_owned()
                }),
                "{name:?}"
            );
        }
        for name in [
            "a\u{0}.png",
            "a\u{1F}.png",
            "a\u{7F}.png",
            "a\u{85}.png",
            "a\tb.png",
        ] {
            assert!(
                matches!(
                    check_media_name(name, &limits()),
                    Err(NameFault::Invalid { .. })
                ),
                "{name:?}"
            );
        }
        assert!(check_media_name(" lead.png", &limits()).is_err());
        assert!(check_media_name("a/ lead.png", &limits()).is_err());
    }

    #[test]
    fn plain_names_in_any_script_are_kept() {
        for name in [
            "cats/001.png",
            "Katzen und Hunde/Bild 1.jpg",
            "café.png",
            "写真/猫.png",
            "кошка.png",
            "notes-of-2024~1.png",
            "a.b.c.png",
            ".hidden.png",
        ] {
            assert_eq!(check_media_name(name, &limits()), Ok(()), "{name:?}");
        }
    }

    #[test]
    fn a_name_has_a_bounded_length() {
        let long = format!("{}.png", "a".repeat(61));
        assert_eq!(
            check_media_name(&long, &limits()),
            Err(NameFault::TooLong { limit: 64 })
        );
        assert_eq!(check_media_name(&long[1..], &limits()), Ok(()));
    }

    #[test]
    fn labels_are_short_plain_text() {
        assert_eq!(check_label("cats", &limits()), Ok(()));
        assert_eq!(check_label("Katzen 2", &limits()), Ok(()));
        for label in [
            "",
            " cats",
            "cats ",
            "a\u{202E}b",
            "a\u{0}b",
            "seventeen bytes!!",
        ] {
            assert!(check_label(label, &limits()).is_err(), "{label:?}");
        }
    }

    #[test]
    fn a_printable_name_shows_what_it_hides() {
        assert_eq!(printable("a\u{202E}b\u{0}c"), "a<U+202E>b<U+0000>c");
        assert_eq!(printable("Katze.png"), "Katze.png");
    }
}
