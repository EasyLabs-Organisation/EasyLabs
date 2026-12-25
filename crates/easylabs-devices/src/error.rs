//! The errors of this crate. Each kind has a stable code `EL-DEVICES-<NNN>`.
//!
//! Codes 001 to 099 are errors of a call ([`DevicesError`]), 101 to 199 errors of a probe
//! ([`ProbeError`]), 201 to 299 reasons and notes of a verdict, 301 to 399 warnings of a
//! selection and 401 to 499 hints of a fit check.

use crate::model::Backend;
use serde::{Deserialize, Serialize};

/// Why a call of this crate failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DevicesError {
    /// The text is not a valid document of the expected kind.
    #[error("the {what} is not valid JSON of its kind: {detail}")]
    Json {
        /// What was read, for example `inventory`.
        what: &'static str,
        /// What the JSON reader found.
        detail: String,
    },
    /// The document has a schema version this crate does not read.
    #[error("the {what} has schema version {found}; this program reads version {supported}")]
    UnsupportedSchemaVersion {
        /// What was read.
        what: &'static str,
        /// The version in the document.
        found: u64,
        /// The version this crate reads.
        supported: u32,
    },
    /// A value cannot be written as JSON.
    #[error("the value cannot be written as JSON: {detail}")]
    NotWritable {
        /// What the writer found.
        detail: String,
    },
    /// A device was named that the inventory does not hold.
    #[error("the inventory holds no device {device}")]
    UnknownDevice {
        /// The device as it was named.
        device: String,
    },
    /// A graphics device was named with an interface it was not reached through.
    #[error("the device {device} was not reached through {backend:?}")]
    UnknownRoute {
        /// The device id.
        device: String,
        /// The interface asked for.
        backend: Backend,
    },
    /// A value of a run plan or a policy is outside its range.
    #[error("{field} is not valid: {reason}")]
    InvalidInput {
        /// The field, for example `batch`.
        field: &'static str,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// A memory estimate exceeds what a 64-bit byte count holds.
    #[error("the memory estimate exceeds 2^64 bytes")]
    EstimateOverflow,
    /// A hardware profile cannot be filled because a part was not detected.
    #[error("the hardware profile cannot be filled: the {missing} is unknown")]
    ProfileIncomplete {
        /// The missing part, for example `main memory`.
        missing: &'static str,
    },
    /// The device a kept choice names is not in the inventory, or cannot be told from
    /// another one.
    #[error("the chosen device \"{device}\" was not found")]
    ChosenDeviceMissing {
        /// The name of the device, or its id if nothing else was kept.
        device: String,
    },
}

impl DevicesError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Json { .. } => "EL-DEVICES-001",
            Self::UnsupportedSchemaVersion { .. } => "EL-DEVICES-002",
            Self::NotWritable { .. } => "EL-DEVICES-003",
            Self::UnknownDevice { .. } => "EL-DEVICES-004",
            Self::UnknownRoute { .. } => "EL-DEVICES-005",
            Self::InvalidInput { .. } => "EL-DEVICES-006",
            Self::EstimateOverflow => "EL-DEVICES-007",
            Self::ProfileIncomplete { .. } => "EL-DEVICES-008",
            Self::ChosenDeviceMissing { .. } => "EL-DEVICES-009",
        }
    }
}

/// Why a probe failed. A failed probe never fails the detection: it is recorded in the
/// inventory and the other probes go on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "error", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProbeError {
    /// The probe does not work on this operating system.
    #[error("this probe does not work on this operating system")]
    Unsupported,
    /// The graphics interface or its driver reported an error.
    #[error("the driver reported an error: {detail}")]
    Driver {
        /// What the driver reported.
        detail: String,
    },
    /// A helper program could not be started.
    #[error("the program {program} could not be started: {detail}")]
    Start {
        /// The program, without its folder.
        program: String,
        /// What the operating system reported.
        detail: String,
    },
    /// A helper program ended with an error.
    #[error("the program {program} ended with {status}: {detail}")]
    Exit {
        /// The program, without its folder.
        program: String,
        /// The exit status as text.
        status: String,
        /// The start of its error output.
        detail: String,
    },
    /// What a helper program or a system file said could not be read.
    #[error("the answer could not be read: {detail}")]
    Answer {
        /// What was wrong with it.
        detail: String,
    },
    /// A system file could not be read.
    #[error("the file {file} could not be read: {detail}")]
    File {
        /// The file, as a path below the system root such as `/proc/meminfo`.
        file: String,
        /// What the operating system reported.
        detail: String,
    },
    /// The probe could not be started on a thread of its own.
    #[error("the probe could not be started: {detail}")]
    Thread {
        /// What the operating system reported.
        detail: String,
    },
    /// The probe stopped its own helper program at the time limit of the caller.
    #[error("the program {program} was stopped at the time limit")]
    Deadline {
        /// The program, without its folder.
        program: String,
    },
}

impl ProbeError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unsupported => "EL-DEVICES-101",
            Self::Driver { .. } => "EL-DEVICES-102",
            Self::Start { .. } => "EL-DEVICES-103",
            Self::Exit { .. } => "EL-DEVICES-104",
            Self::Answer { .. } => "EL-DEVICES-105",
            Self::File { .. } => "EL-DEVICES-106",
            Self::Thread { .. } => "EL-DEVICES-107",
            Self::Deadline { .. } => "EL-DEVICES-108",
        }
    }

    /// This error with every text in it made fit to be shown: one line without control
    /// characters, without the folders of this computer that name its user or its work
    /// (the home, temporary and current folders), and at most 300 characters long. [`crate::detect`] records only cleaned errors.
    #[must_use]
    pub fn cleaned(self) -> Self {
        match self {
            Self::Unsupported => Self::Unsupported,
            Self::Driver { detail } => Self::Driver {
                detail: clean(&detail),
            },
            Self::Start { program, detail } => Self::Start {
                program: clean(&program),
                detail: clean(&detail),
            },
            Self::Exit {
                program,
                status,
                detail,
            } => Self::Exit {
                program: clean(&program),
                status: clean(&status),
                detail: clean(&detail),
            },
            Self::Answer { detail } => Self::Answer {
                detail: clean(&detail),
            },
            Self::File { file, detail } => Self::File {
                file: clean(&file),
                detail: clean(&detail),
            },
            Self::Thread { detail } => Self::Thread {
                detail: clean(&detail),
            },
            Self::Deadline { program } => Self::Deadline {
                program: clean(&program),
            },
        }
    }
}

/// The most characters of one text in a [`ProbeError`].
pub(crate) const MAX_DETAIL: usize = 300;

/// `text` as it goes into an error: [`clean_text`] cut after [`MAX_DETAIL`] characters.
pub(crate) fn clean(text: &str) -> String {
    clean_text(text, MAX_DETAIL)
}

/// The most characters of a name that an operating system or a driver reports.
pub(crate) const MAX_NAME: usize = 200;

/// A name as an operating system or a driver reports it: [`clean_text`] cut after
/// [`MAX_NAME`] characters. Such names come from programs and files this crate does not
/// control.
pub(crate) fn clean_name(text: &str) -> String {
    clean_text(text, MAX_NAME)
}

/// The one cleaning of every text this crate shows, stores or reports that comes from
/// outside it: names of devices and drivers, and the texts of errors.
///
/// - Control characters (such as the colour codes of a terminal and line breaks) become
///   spaces.
/// - Characters that change how a text is shown without being seen are removed: the
///   format characters of Unicode (among them the controls of the writing direction,
///   U+202A to U+202E and U+2066 to U+2069, the zero-width characters U+200B to U+200D,
///   U+2060 and the byte order mark U+FEFF) and other invisible fillers
///   ([`is_invisible`]).
/// - The folders of this computer that name its user or its work (home, app data,
///   temporary and current folder) become a placeholder, whatever the case of their
///   letters and whichever slash separates their parts.
/// - The name of the user and of the computer become `<user>` and `<computer>` wherever
///   they stand as a word of their own, also without a folder (`HOST\name`), whatever the
///   case of their letters. Names shorter than three characters are left alone: they
///   would hide parts of ordinary words.
/// - Runs of white space become one space; the text is cut after `limit` characters.
///
/// Cleaning a cleaned text changes nothing.
pub(crate) fn clean_text(text: &str, limit: usize) -> String {
    // The folders and names of this computer are looked up once: a detection cleans
    // hundreds of texts.
    static PRIVATE: std::sync::OnceLock<Private> = std::sync::OnceLock::new();
    clean_with(text, limit, PRIVATE.get_or_init(Private::of_this_computer))
}

/// What [`clean_text`] hides: folders with their placeholders (longest first) and names
/// with theirs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Private {
    /// Folders and the placeholder of each.
    pub(crate) folders: Vec<(String, &'static str)>,
    /// Names of the user and the computer and the placeholder of each.
    pub(crate) names: Vec<(String, &'static str)>,
}

impl Private {
    /// The folders and names of this computer, as its environment names them.
    pub(crate) fn of_this_computer() -> Self {
        let names = [
            ("USERNAME", "<user>"),
            ("USER", "<user>"),
            ("LOGNAME", "<user>"),
            ("COMPUTERNAME", "<computer>"),
            ("HOSTNAME", "<computer>"),
        ]
        .into_iter()
        .filter_map(|(variable, placeholder)| {
            Some((
                std::env::var_os(variable)?
                    .to_string_lossy()
                    .trim()
                    .to_owned(),
                placeholder,
            ))
        })
        .chain(
            computer_names()
                .into_iter()
                .map(|name| (name.trim().to_owned(), "<computer>")),
        )
        .collect();
        Self {
            folders: private_folders(),
            names,
        }
    }
}

/// The name of this computer as its system keeps it, for a program whose environment does not
/// hold it.
#[cfg(not(target_os = "macos"))]
fn computer_names() -> Vec<String> {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .into_iter()
        .collect()
}

/// The name of this Mac in its network, `Name.local`, and the same without the ending. It often
/// holds the name of its owner, and the environment of a program never does.
#[cfg(target_os = "macos")]
fn computer_names() -> Vec<String> {
    let Ok(name) = easylabs_caps::sysctl::text(c"kern.hostname") else {
        return Vec::new();
    };
    let short = name.split('.').next().unwrap_or_default().to_owned();
    vec![name, short]
}

/// [`clean_text`] with the private folders and names given.
pub(crate) fn clean_with(text: &str, limit: usize, private: &Private) -> String {
    let printable: String = text
        .chars()
        .filter(|character| !is_invisible(*character))
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let hidden = hide_names(&hide_folders(printable, &private.folders), &private.names);
    let words: Vec<&str> = hidden.split_whitespace().collect();
    words.join(" ").chars().take(limit).collect()
}

/// Whether `character` changes how a text is shown without being seen itself: a format
/// character of Unicode (general category Cf), a variation selector, the combining
/// grapheme joiner, or a filler that shows as nothing (the Hangul fillers, the Mongolian
/// free variation selectors, the invisible Khmer vowels).
pub(crate) fn is_invisible(character: char) -> bool {
    const RANGES: &[(u32, u32)] = &[
        // Format characters (Cf), Unicode 15.
        (0x00AD, 0x00AD),
        (0x0600, 0x0605),
        (0x061C, 0x061C),
        (0x06DD, 0x06DD),
        (0x070F, 0x070F),
        (0x0890, 0x0891),
        (0x08E2, 0x08E2),
        (0x180E, 0x180E),
        (0x200B, 0x200F),
        (0x202A, 0x202E),
        (0x2060, 0x2064),
        (0x2066, 0x206F),
        (0xFEFF, 0xFEFF),
        (0xFFF9, 0xFFFB),
        (0x110BD, 0x110BD),
        (0x110CD, 0x110CD),
        (0x13430, 0x1343F),
        (0x1BCA0, 0x1BCA3),
        (0x1D173, 0x1D17A),
        (0xE0001, 0xE0001),
        (0xE0020, 0xE007F),
        // Other characters that show as nothing.
        (0x034F, 0x034F),
        (0x115F, 0x1160),
        (0x17B4, 0x17B5),
        (0x180B, 0x180D),
        (0x180F, 0x180F),
        (0x3164, 0x3164),
        (0xFE00, 0xFE0F),
        (0xFFA0, 0xFFA0),
        (0xE0100, 0xE01EF),
    ];
    let code = u32::from(character);
    RANGES
        .iter()
        .any(|&(first, last)| first <= code && code <= last)
}

/// The placeholders [`clean_text`] writes. A name inside one is not hidden again, so that
/// cleaning twice changes nothing.
const PLACEHOLDERS: [&str; 6] = [
    "<user>",
    "<computer>",
    "<home>",
    "<app data>",
    "<temp>",
    "<current folder>",
];

/// `text` with every name of `names` that stands as a word of its own replaced by its
/// placeholder, whatever the case of its letters. A word ends where a letter or digit
/// meets a character that is none.
fn hide_names(text: &str, names: &[(String, &'static str)]) -> String {
    let mut names: Vec<(Vec<char>, &str)> = names
        .iter()
        .filter(|(name, _)| name.chars().count() >= 3)
        .map(|(name, placeholder)| (name.chars().map(fold).collect(), *placeholder))
        .collect();
    names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    if names.is_empty() {
        return text.to_owned();
    }
    let characters: Vec<char> = text.chars().collect();
    let folded: Vec<char> = characters.iter().map(|&c| fold(c)).collect();
    let word = |at: Option<&char>| at.is_some_and(|c| c.is_alphanumeric());
    let mut hidden = String::with_capacity(text.len());
    let mut index = 0;
    while index < characters.len() {
        // A placeholder written before is kept as it is.
        let kept = PLACEHOLDERS.iter().find(|placeholder| {
            let length = placeholder.chars().count();
            characters
                .get(index..index + length)
                .is_some_and(|part| part.iter().copied().eq(placeholder.chars()))
        });
        if let Some(placeholder) = kept {
            hidden.push_str(placeholder);
            index += placeholder.chars().count();
            continue;
        }
        let starts_word = index == 0 || !word(characters.get(index - 1));
        let found = starts_word
            .then(|| {
                names.iter().find(|(name, _)| {
                    let end = index + name.len();
                    folded.get(index..end) == Some(name.as_slice()) && !word(characters.get(end))
                })
            })
            .flatten();
        match found {
            Some((name, placeholder)) => {
                hidden.push_str(placeholder);
                index += name.len();
            }
            None => {
                hidden.extend(characters.get(index));
                index += 1;
            }
        }
    }
    hidden
}

/// `text` with every folder of `folders` replaced by its placeholder, whatever the case of
/// its letters and whichever slash separates its parts.
fn hide_folders(text: String, folders: &[(String, &'static str)]) -> String {
    let needles: Vec<(Vec<char>, &str)> = folders
        .iter()
        .map(|(folder, placeholder)| (folder.chars().map(fold).collect(), *placeholder))
        .collect();
    if needles.is_empty() {
        return text;
    }
    let folded: Vec<(usize, char)> = text
        .char_indices()
        .map(|(at, character)| (at, fold(character)))
        .collect();
    let mut hidden = String::with_capacity(text.len());
    let mut done = 0;
    let mut index = 0;
    while index < folded.len() {
        // The needles are longest first, so the longest folder found here is hidden.
        let found = needles.iter().find(|(needle, _)| {
            folded
                .get(index..index + needle.len())
                .is_some_and(|part| part.iter().map(|(_, c)| *c).eq(needle.iter().copied()))
        });
        match found {
            Some((needle, placeholder)) => {
                hidden.push_str(&text[done..folded[index].0]);
                hidden.push_str(placeholder);
                index += needle.len();
                done = folded.get(index).map_or(text.len(), |(at, _)| *at);
            }
            None => index += 1,
        }
    }
    hidden.push_str(&text[done..]);
    hidden
}

/// `character` as it is compared with a folder: in lower case, and `/` as `\\`.
fn fold(character: char) -> char {
    if character == '/' {
        return '\\';
    }
    character.to_lowercase().next().unwrap_or(character)
}

/// The folders of this computer that error texts do not show, longest first, with the
/// placeholder each is replaced by. Folders shorter than four characters (such as `/` or
/// `C:\\`) name nobody and are left alone.
fn private_folders() -> Vec<(String, &'static str)> {
    let mut folders: Vec<(String, &'static str)> = [
        ("LOCALAPPDATA", "<app data>"),
        ("APPDATA", "<app data>"),
        ("TEMP", "<temp>"),
        ("TMP", "<temp>"),
        ("USERPROFILE", "<home>"),
        ("HOME", "<home>"),
    ]
    .into_iter()
    .filter_map(|(name, placeholder)| {
        Some((
            std::env::var_os(name)?.to_string_lossy().into_owned(),
            placeholder,
        ))
    })
    .chain([
        (
            std::env::temp_dir().to_string_lossy().into_owned(),
            "<temp>",
        ),
        (
            std::env::current_dir()
                .map(|folder| folder.to_string_lossy().into_owned())
                .unwrap_or_default(),
            "<current folder>",
        ),
    ])
    .map(|(folder, placeholder)| {
        let folder = folder.trim();
        let folder = folder.strip_prefix(r"\\?\").unwrap_or(folder);
        (folder.trim_end_matches(['\\', '/']).to_owned(), placeholder)
    })
    .filter(|(folder, _)| folder.chars().count() >= 4)
    .collect();
    folders.sort_by_key(|(folder, _)| std::cmp::Reverse(folder.len()));
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made-up folders and names, never those of the computer the tests run on.
    fn private() -> Private {
        Private {
            folders: vec![
                (r"C:\Users\Quentin Example".to_owned(), "<home>"),
                ("/tmp/work-of-someone".to_owned(), "<temp>"),
            ],
            names: vec![
                ("Quentin".to_owned(), "<user>"),
                ("WORKSTATION-7".to_owned(), "<computer>"),
                ("ab".to_owned(), "<user>"),
            ],
        }
    }

    #[test]
    fn names_of_the_user_and_the_computer_are_hidden_also_without_a_folder() {
        let cleaned = clean_with(
            r"access denied for WORKSTATION-7\quentin in c:/users/QUENTIN EXAMPLE/x",
            MAX_DETAIL,
            &private(),
        );
        assert_eq!(cleaned, r"access denied for <computer>\<user> in <home>/x");
        // Only words of their own: a longer word that begins with the name stays.
        assert_eq!(
            clean_with("Quentins workstation-7b", MAX_DETAIL, &private()),
            "Quentins workstation-7b"
        );
        // Names shorter than three characters would hide parts of ordinary words.
        assert_eq!(clean_with("ab abc", MAX_DETAIL, &private()), "ab abc");
    }

    #[test]
    fn invisible_and_turning_characters_are_removed_and_control_characters_are_spaces() {
        let spoiled = "\u{202e}Exa\u{200b}mple\u{feff} \u{2066}NPU\u{2069}\u{1b}[2J\u{7}x\u{e0001}";
        let cleaned = clean_with(spoiled, MAX_NAME, &Private::default());
        assert_eq!(cleaned, "Example NPU [2J x");
        assert!(!cleaned.chars().any(|c| c.is_control() || is_invisible(c)));
        // Every format character a turning text needs is caught.
        for code in (0x202A..=0x202E)
            .chain(0x2066..=0x2069)
            .chain(0x200B..=0x200F)
        {
            let character = char::from_u32(code).unwrap();
            assert!(is_invisible(character), "U+{code:04X}");
        }
        assert!(!is_invisible('a') && !is_invisible('ü') && !is_invisible(' '));
    }

    #[test]
    fn cleaning_twice_changes_nothing() {
        for text in [
            "WORKSTATION-7\\Quentin \u{202e} C:\\Users\\Quentin Example\\AppData",
            "<user> and <computer> stay",
            "plain",
            "",
        ] {
            let once = clean_with(text, 40, &private());
            assert_eq!(clean_with(&once, 40, &private()), once, "{text:?}");
            assert!(once.chars().count() <= 40);
        }
    }
}
