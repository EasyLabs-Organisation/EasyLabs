//! The language of the computer, for the first start: German or English if the computer
//! uses one of them, otherwise English.
//!
//! Read without `unsafe`: from the variables `LC_ALL`, `LC_MESSAGES` and `LANG` where the
//! system sets them, else under Windows from the user's entries in the registry, read with
//! the system program `reg`, and on a Mac from the languages the person prefers. Called once
//! before the window opens, never while a frame is drawn.

use easylabs_i18n::Language;

/// The language EasyLabs starts in on this computer: the language of the system if it is
/// German or English, otherwise English.
pub fn system_language() -> Language {
    system_language_tag()
        .and_then(|tag| language_from_tag(&tag))
        .unwrap_or(Language::En)
}

/// The language of a tag such as `de-DE`, `de_AT.UTF-8` or `en-US`; `None` for every other
/// language.
pub fn language_from_tag(tag: &str) -> Option<Language> {
    let primary: String = tag
        .trim()
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_ascii_lowercase();
    match primary.as_str() {
        "de" => Some(Language::De),
        "en" => Some(Language::En),
        _ => None,
    }
}

/// The first language a `reg query` printed for a value of type `REG_SZ` or
/// `REG_MULTI_SZ`.
pub fn tag_from_reg_output(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let _name = parts.next()?;
        let kind = parts.next()?;
        if kind != "REG_SZ" && kind != "REG_MULTI_SZ" {
            return None;
        }
        let value = parts.next()?;
        let first = value.split("\\0").next()?.trim();
        (!first.is_empty()).then(|| first.to_owned())
    })
}

/// The language tag of the system, if one can be found.
fn system_language_tag() -> Option<String> {
    for variable in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(variable) {
            let value = value.trim();
            if !value.is_empty() && value != "C" && value != "POSIX" {
                return Some(value.to_owned());
            }
        }
    }
    desktop_language_tag()
}

#[cfg(windows)]
fn desktop_language_tag() -> Option<String> {
    use std::os::windows::process::CommandExt as _;
    /// Starts a console program without showing a console window.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let entries = [
        (r"HKCU\Control Panel\Desktop", "PreferredUILanguages"),
        (
            r"HKCU\Control Panel\Desktop\MuiCached",
            "MachinePreferredUILanguages",
        ),
        (r"HKCU\Control Panel\International", "LocaleName"),
    ];
    entries.iter().find_map(|(key, value)| {
        // From the system folder, never a "reg" found in the working folder or through PATH.
        let output = std::process::Command::new(crate::services::system_program("reg.exe")?)
            .args(["query", key, "/v", value])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        tag_from_reg_output(&String::from_utf8_lossy(&output.stdout))
    })
}

/// A program that was started from the Finder gets none of the variables.
#[cfg(target_os = "macos")]
fn desktop_language_tag() -> Option<String> {
    let languages = easylabs_caps::desktop::preferred_languages();
    languages.into_iter().next()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn desktop_language_tag() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_and_english_tags_are_known_others_are_not() {
        assert_eq!(language_from_tag("de-DE"), Some(Language::De));
        assert_eq!(language_from_tag("de_AT.UTF-8"), Some(Language::De));
        assert_eq!(language_from_tag("EN-us"), Some(Language::En));
        assert_eq!(language_from_tag("fr-FR"), None);
        assert_eq!(language_from_tag(""), None);
        assert_eq!(language_from_tag("dex"), None);
    }

    #[test]
    fn the_value_is_read_from_what_reg_prints() {
        let single = "\r\nHKEY_CURRENT_USER\\Control Panel\\International\r\n    LocaleName    REG_SZ    de-DE\r\n\r\n";
        assert_eq!(tag_from_reg_output(single).as_deref(), Some("de-DE"));
        let multi = "HKEY_CURRENT_USER\\Control Panel\\Desktop\n    PreferredUILanguages    REG_MULTI_SZ    en-US\\0de-DE\n";
        assert_eq!(tag_from_reg_output(multi).as_deref(), Some("en-US"));
        assert_eq!(tag_from_reg_output("nothing here"), None);
    }
}
