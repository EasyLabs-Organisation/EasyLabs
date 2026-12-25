//! Names that mean another file than they seem to: short 8.3 names, and names that differ
//! in case only.

/// The longest part before the dot of a short 8.3 name.
const SHORT_STEM_CHARACTERS: usize = 8;
/// The longest part after the dot of a short 8.3 name.
const SHORT_EXTENSION_CHARACTERS: usize = 3;

/// Whether `name`, one file or folder name, has the form of a short 8.3 name such as
/// `PROGRA~1` or `A-LONG~1.JSO`, in any case.
///
/// On a volume that makes short names, Windows gives every long name a second, short one:
/// up to eight characters that end in `~` and a number, a dot and up to three more. That
/// name reaches the file with the long name, so a path in a project could name another
/// file than its text shows, and two paths could be one file. Whether a volume makes short
/// names, and which short name a file has, is not known from the text, so every name of
/// this form is refused by the path rules. A long name with a tilde, such as
/// `notes-of-2024~1.txt` or `notes~1.json`, stays allowed.
///
/// The form: at most one dot; before it at most 8 characters ending in `~` and at least one
/// ASCII digit; after it at most 3 characters.
pub fn is_short_name(name: &str) -> bool {
    let (stem, extension) = name.split_once('.').unwrap_or((name, ""));
    if extension.contains('.')
        || stem.chars().count() > SHORT_STEM_CHARACTERS
        || extension.chars().count() > SHORT_EXTENSION_CHARACTERS
    {
        return false;
    }
    let digits = stem.trim_end_matches(|character: char| character.is_ascii_digit());
    digits.len() < stem.len() && digits.ends_with('~')
}

/// The key under which Windows compares `name`: names with the same key are one file
/// there, whatever their case. `name` may be one name or a path written with `/`.
///
/// Windows compares names by their upper case, so the key is the upper case of `name`:
/// `Model.bin` and `model.BIN` have one key, and so have the long `ſ` and `s`. Where the
/// upper case of one character is several (`ß` is `SS`), the key counts names as one that
/// Windows keeps apart; it errs on the side of a collision. macOS also takes letters with
/// a combined accent as one with their precomposed form; the key does not, so two such
/// names have two keys.
pub fn file_name_key(name: &str) -> String {
    name.to_uppercase()
}

/// The name a message uses for `path`: its last part, with hidden characters made visible,
/// so that a message never names the folders of the machine.
pub(crate) fn shown_name(path: &std::path::Path) -> String {
    let last = path
        .components()
        .next_back()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .unwrap_or_default();
    crate::graph_error::printable(&last)
}

/// The first two names of `names` that have the same [`file_name_key`], in the order
/// they come: two names that are one file on Windows and macOS, though they may be two on
/// Linux. Two equal names are such a pair too.
pub fn find_case_collision<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> Option<(&'a str, &'a str)> {
    let mut seen = std::collections::BTreeMap::new();
    for name in names {
        if let Some(first) = seen.insert(file_name_key(name), name) {
            return Some((first, name));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::is_short_name;

    #[test]
    fn the_form_of_a_short_name_is_read_from_its_parts() {
        assert!(is_short_name("PROGRA~1"));
        assert!(is_short_name("progra~1.txt"));
        assert!(!is_short_name("PROGRA~"));
        assert!(!is_short_name("PROGRA~1.TEXT"));
        assert!(!is_short_name("PROGRAMS~1"));
        assert!(!is_short_name(""));
    }
}
