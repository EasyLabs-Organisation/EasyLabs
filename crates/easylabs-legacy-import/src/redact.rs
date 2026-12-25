//! Places and names of this machine, kept out of every error, report and message of the
//! importer.
//!
//! An old file may hold the path of its folder or of the home folder of its user as text,
//! an error of the system may name the user or the computer, and an error, a report or a
//! summary shows such texts. Every preview, shortened text, field name, problem message and
//! text of an error made on a thread has them replaced by a label such as `<home>`, before
//! it is cut to its length, so that no part of a place is left over either. The places and
//! names of this machine are always replaced, whichever entry point was called; while a
//! [`Redaction`] lives, the places it names (the folders an entry point reads from and
//! writes into) are replaced too. Every file the migration writes about the old files
//! passes [`scrub`] as a whole before it is written, which replaces them in every text and
//! key once more.
//!
//! Replaced are: the places an entry point names (the old and the new folder, the folder of
//! a file it reads) and every folder above them up to the root of the drive (a file may
//! name a folder next to the old folder: `<above the old folder>\data`), the home folder,
//! the folders for temporary files and for the data of programs, each in every form a text
//! may hold it (with `\` or `/`, as JSON writes it
//! inside a text, without the `\\?\` prefix Windows gives a full path), whatever the case of
//! its letters. A place given as one word, such as `new`, is replaced only in full, as the
//! folder it leads to: any text may hold the word alone.
//!
//! What a path names below such a label stays, for it says which file is meant. But a folder
//! next to a project is often named after it (`Meier` and `Meier letters`), and its name would
//! tell what the label hides. So the words in the names of the old and the new folder and of
//! the folders above them are replaced there as well, each by the label of the folder it comes
//! from: `<above the old folder>\<old folder> letters`.
//!
//! The name of the user and that of the computer are replaced wherever they stand as a word of
//! their own. The name of the computer is
//! also read from the system where the environment does not give it (`/proc/sys/kernel/hostname`
//! and `/etc/hostname` on Linux). Names shorter than three characters are left alone: they would
//! hide parts of ordinary words.
//! The start of a place that a lower layer cut off (where the text ends or a cut mark `...`
//! or `…` follows) is replaced too, so that no part of a place is left over.
//!
//! A user can be called like a word of the old files, such as `graph` or `runner`. The fixed
//! names of the fields and formats of these files (`runner_sha256`, the module `field_names`)
//! are the same on every machine and tell nothing, so they stay where a field is named: as a key
//! ([`redact_key`]), in the place of a field ([`redact_field`]) and in a sentence of this crate
//! ([`redact_sentence`]). In a value and in the name of a file ([`redact`]) such a word is
//! replaced as any other, so a name of a file goes through [`redact`] before it becomes part of
//! a sentence.
//!
//! The unchanged copies of the old files and the files carried from them keep their texts
//! as they are (the module `places` lists those that hold a place or a name of this
//! machine), and so does the data an entry point hands back (the JSON it read, the graph
//! it made). Paths inside the old folder are kept too: the copies carry the same names.

use crate::{field_names::is_field, path::is_plain};
use easylabs_ir::PREVIEW_CHARACTERS;
use serde_json::Value;
use std::{
    borrow::Cow,
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::OnceLock,
};

/// What is replaced: places (folded, longest first) and names (folded, longest first),
/// each with its label.
#[derive(Default, Clone)]
struct Replaced {
    places: Vec<(Vec<char>, &'static str)>,
    names: Vec<(Vec<char>, &'static str)>,
    /// The words in the names of the old and the new folder and of the folders above them
    /// (folded), each with the label of its folder: replaced only where a path goes on below a
    /// label (see [`without_shared_words`]).
    words: Vec<(Vec<char>, &'static str)>,
    /// The characters a place or a name begins with, each once: nothing is replaced at
    /// another character of a text, and nearly all of a text are others.
    begins: Vec<char>,
}

impl Replaced {
    /// These and `places` and `names` besides.
    fn with(&self, places: &[(&Path, &'static str)], names: &[(String, &'static str)]) -> Self {
        let mut more = self.clone();
        for (place, label) in places {
            more.places.extend(place_forms(place, label));
            more.words.extend(words_of_name(place, label));
        }
        more.names.extend(
            names
                .iter()
                .filter(|(name, _)| name.chars().count() >= 3)
                .map(|(name, label)| (name.chars().map(fold).collect(), *label)),
        );
        // A place named twice keeps its first label: the places of this machine and of an
        // outer redaction come first. So does a word.
        for list in [&mut more.places, &mut more.words] {
            let mut seen = std::collections::HashSet::new();
            list.retain(|(text, _)| seen.insert(text.clone()));
        }
        more.places
            .sort_by_key(|(text, _)| std::cmp::Reverse(text.len()));
        more.names
            .sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        more.names.dedup();
        more.begins = more
            .places
            .iter()
            .chain(&more.names)
            .filter_map(|(text, _)| text.first().copied())
            .collect();
        more.begins.sort_unstable();
        more.begins.dedup();
        more
    }
}

/// Every form a text may hold `place` in, folded, each with `label`. None for a relative path
/// of one folder: that is a word any text may hold.
fn place_forms(place: &Path, label: &'static str) -> Vec<(Vec<char>, &'static str)> {
    let shown = place.display().to_string();
    let plain = shown.strip_prefix(r"\\?\").unwrap_or(&shown).to_owned();
    let plain = plain.trim_end_matches(['\\', '/']).to_owned();
    let mut forms = Vec::new();
    if !plain.contains(['\\', '/', ':']) {
        return forms;
    }
    for form in [plain.clone(), plain.replace('\\', "/")] {
        let escaped = form.replace('\\', "\\\\");
        for text in [form, escaped] {
            if text.chars().count() > 3 {
                forms.push((text.chars().map(fold).collect::<Vec<char>>(), label));
            }
        }
    }
    forms
}

/// The words in the name of `place`, folded, each with `label`, if it is the old or the new
/// folder or a folder above one of them: people name these, and name others after them. As a
/// name, a word of fewer than three characters is left out.
fn words_of_name(place: &Path, label: &'static str) -> Vec<(Vec<char>, &'static str)> {
    let given = matches!(
        label,
        "<old folder>" | "<new folder>" | "<above the old folder>" | "<above the new folder>"
    );
    let name = place.file_name().filter(|_| given).unwrap_or_default();
    name.to_string_lossy()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3)
        .map(|word| (word.chars().map(fold).collect(), label))
        .collect()
}

/// The places of this machine as its environment names them, each with its label.
fn machine_places() -> Vec<(PathBuf, &'static str)> {
    let mut places: Vec<(PathBuf, &'static str)> = [
        ("USERPROFILE", "<home>"),
        ("HOME", "<home>"),
        ("TEMP", "<temp>"),
        ("TMP", "<temp>"),
        ("TMPDIR", "<temp>"),
        ("LOCALAPPDATA", "<app data>"),
        ("APPDATA", "<app data>"),
    ]
    .into_iter()
    .filter_map(|(variable, label)| Some((std::env::var_os(variable)?.into(), label)))
    .collect();
    places.push((std::env::temp_dir(), "<temp>"));
    places
}

/// The names of the user and of the computer of this machine, each with its label: from
/// the environment, and the name of the computer also from `computer_files` where the
/// system keeps it, so that a missing variable does not leave it shown.
fn machine_names(computer_files: &[&Path]) -> Vec<(String, &'static str)> {
    let mut names: Vec<(String, &'static str)> = [
        ("USERNAME", "<user>"),
        ("USER", "<user>"),
        ("LOGNAME", "<user>"),
        ("COMPUTERNAME", "<computer>"),
        ("HOSTNAME", "<computer>"),
    ]
    .into_iter()
    .filter_map(|(variable, label)| {
        let name = std::env::var_os(variable)?;
        Some((name.to_string_lossy().trim().to_owned(), label))
    })
    .collect();
    for file in computer_files {
        if let Ok(text) = std::fs::read_to_string(file) {
            // The first line; a host name holds no space.
            let name = text.lines().next().unwrap_or_default().trim();
            if !name.is_empty() && name.len() <= 255 {
                names.push((name.to_owned(), "<computer>"));
            }
        }
    }
    names
}

/// The files in which the system keeps the name of the computer.
const COMPUTER_FILES: [&str; 2] = ["/proc/sys/kernel/hostname", "/etc/hostname"];

/// What is always replaced: the places and names of this machine, read once.
fn machine() -> &'static Replaced {
    static MACHINE: OnceLock<Replaced> = OnceLock::new();
    MACHINE.get_or_init(|| {
        let places = machine_places();
        let places: Vec<(&Path, &'static str)> = places
            .iter()
            .map(|(place, label)| (place.as_path(), *label))
            .collect();
        let files: Vec<&Path> = COMPUTER_FILES.iter().map(Path::new).collect();
        Replaced::default().with(&places, &machine_names(&files))
    })
}

thread_local! {
    /// What the innermost living [`Redaction`] of this thread replaces; `None` where no
    /// redaction lives, and then the places and names of this machine are replaced.
    static REPLACED: RefCell<Option<Rc<Replaced>>> = const { RefCell::new(None) };
}

/// The labels this module writes. A name inside one is not replaced again, so that
/// replacing twice changes nothing.
const LABELS: [&str; 9] = [
    "<above the old folder>",
    "<above the new folder>",
    "<old folder>",
    "<new folder>",
    "<home>",
    "<temp>",
    "<app data>",
    "<user>",
    "<computer>",
];

/// The places an entry point names; they are replaced on this thread until the value is
/// dropped, besides what was replaced before. Redactions nest: dropping one brings back
/// what the one before it replaced.
pub(crate) struct Redaction {
    /// What was replaced before this redaction.
    before: Option<Rc<Replaced>>,
}

impl Redaction {
    /// Replaces each of `places` by its label from now on, on this thread, together with
    /// what is replaced already: the places and names of this machine, and those of a
    /// redaction that lives around this one. The folders above the old and the new folder
    /// are replaced as well (see [`folders_above`]): a file of the old folder may name a
    /// folder next to it, and that folder is a place of this machine too. A relative path is
    /// replaced as the folder it leads to as well.
    pub(crate) fn install(places: &[(&Path, &'static str)]) -> Self {
        let full: Vec<(PathBuf, &'static str)> = places
            .iter()
            .filter(|(place, _)| place.is_relative())
            .filter_map(|(place, label)| Some((std::path::absolute(place).ok()?, *label)))
            .collect();
        let full = full.iter().map(|(place, label)| (place.as_path(), *label));
        let mut every: Vec<(&Path, &'static str)> = Vec::with_capacity(places.len());
        for (place, label) in places.iter().copied().chain(full) {
            every.push((place, label));
            if let Some(above) = above(label) {
                every.extend(folders_above(place).map(|folder| (folder, above)));
            }
        }
        let now = REPLACED.with(|current| current.borrow().clone());
        let replaced = match &now {
            Some(outer) => outer.with(&every, &[]),
            None => machine().with(&every, &[]),
        };
        Self::replace(replaced)
    }

    /// The places of `path`, a file an entry point reads, and of the folder it lies in,
    /// replaced as the old folder from now on.
    pub(crate) fn of_file(path: &Path) -> Self {
        let folder = path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty());
        let resolved = folder.and_then(|folder| std::fs::canonicalize(folder).ok());
        let mut places: Vec<(&Path, &'static str)> = Vec::new();
        places.extend(folder.map(|folder| (folder, "<old folder>")));
        places.extend(resolved.as_deref().map(|folder| (folder, "<old folder>")));
        Self::install(&places)
    }

    /// Replaces exactly `places` and `names` from now on, on this thread, and not the
    /// places and names of this machine.
    #[cfg(test)]
    pub(crate) fn install_with(
        places: &[(&Path, &'static str)],
        names: &[(String, &'static str)],
    ) -> Self {
        Self::replace(Replaced::default().with(places, names))
    }

    /// Replaces what `replaced` names from now on, on this thread.
    fn replace(replaced: Replaced) -> Self {
        let before = REPLACED.with(|current| current.borrow_mut().replace(Rc::new(replaced)));
        Self { before }
    }
}

/// The label of the folders above a place with `label`, for the places whose surroundings
/// are replaced too.
fn above(label: &str) -> Option<&'static str> {
    match label {
        "<old folder>" => Some("<above the old folder>"),
        "<new folder>" => Some("<above the new folder>"),
        _ => None,
    }
}

/// The folders above `place` up to the root of its drive, without the root itself: a path
/// from the root says only which drive it is on. None for a relative path, whose folders
/// are words that any text may hold.
fn folders_above(place: &Path) -> impl Iterator<Item = &Path> {
    let absolute = place.is_absolute();
    place
        .ancestors()
        .skip(1)
        .filter(move |folder| absolute && folder.parent().is_some())
}

impl Drop for Redaction {
    fn drop(&mut self) {
        let before = self.before.take();
        REPLACED.with(|current| *current.borrow_mut() = before);
    }
}

/// `character` as it is compared: in lower case, as Windows compares paths, also beyond
/// ASCII (`Ü` and `ü` are one letter).
fn fold(character: char) -> char {
    if character.is_ascii() {
        return character.to_ascii_lowercase();
    }
    character.to_lowercase().next().unwrap_or(character)
}

/// Where a text may hold the fixed names of fields and formats of old files.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fixed {
    /// Nowhere: it is a value or the name of a file, or may be one.
    Nowhere,
    /// Between its dots: it is the place of a field, as the module `path` writes it.
    InField,
    /// Where it says that it names a field or a format: it is a sentence of this crate.
    InSentence,
}

/// `text` with every place and name replaced by its label: those of the innermost living
/// [`Redaction`] of this thread, or else those of this machine.
pub(crate) fn redact(text: &str) -> Cow<'_, str> {
    clean(text, Fixed::Nowhere)
}

/// As [`redact`], for one key of an old file: the fixed name of a field stays.
pub(crate) fn redact_key(key: &str) -> Cow<'_, str> {
    if is_field(key) {
        return Cow::Borrowed(key);
    }
    redact(key)
}

/// As [`redact`], for the place of a field, such as `training.steps`: the fixed names in it
/// stay.
pub(crate) fn redact_field(field: &str) -> Cow<'_, str> {
    clean(field, Fixed::InField)
}

/// As [`redact`], for a sentence of this crate, such as the message of an error: the fixed names
/// of the fields and formats it names stay.
pub(crate) fn redact_sentence(sentence: &str) -> Cow<'_, str> {
    clean(sentence, Fixed::InSentence)
}

/// `text` with every place and name replaced but where `fixed` lets a fixed name stand.
fn clean(text: &str, fixed: Fixed) -> Cow<'_, str> {
    let installed = REPLACED.with(|current| current.borrow().clone());
    let replaced: &Replaced = installed.as_deref().unwrap_or_else(|| machine());
    match without_places(text, replaced, fixed) {
        Cow::Borrowed(text) => without_shared_words(text, &replaced.words),
        Cow::Owned(text) => Cow::Owned(without_shared_words(&text, &replaced.words).into_owned()),
    }
}

/// Whether the characters `start..end` of `text`, which would be replaced, are part of a fixed
/// name that `fixed` lets stand there.
///
/// In the place of a field that is each name between its dots, and a word in parentheses that
/// stands for the whole file, such as `(split)`.
///
/// In a sentence it is the name of a format, or the whole place of a field made of nothing but
/// fixed names: `training.steps`, but not the file `training.json`. A single word there may be a
/// name as well, so it counts only where the sentence says that it is a field: `: graph: ` or
/// `field "graph"`.
fn in_fixed_name(text: &[char], start: usize, end: usize, fixed: Fixed) -> bool {
    if fixed == Fixed::Nowhere {
        return false;
    }
    let goes_on = |c: &&char| match c {
        '_' | '-' => true,
        '.' | '[' | ']' | '*' => fixed == Fixed::InSentence,
        _ => c.is_ascii_alphanumeric(),
    };
    // The place of a field is not longer. Without a bound, a text of one endless word would be
    // read again for every name in it.
    let most = 4 * PREVIEW_CHARACTERS;
    let before = text[..start].iter().rev().take(most);
    let from = start - before.take_while(goes_on).count();
    let after = text[end..].iter().take(most);
    let to = end + after.take_while(goes_on).count();
    let name: String = text[from..to].iter().collect();
    let (before, after) = (&text[..from], &text[to..]);
    let between = |one: &[char], other: &[char]| before.ends_with(one) && after.starts_with(other);
    if fixed == Fixed::InField {
        let begins = matches!(before.last(), None | Some('.')) || before.ends_with(&[':', ' ']);
        let ends = matches!(after.first(), None | Some('.' | '['));
        return is_field(&name) && ((begins && ends) || between(&['('], &[')']));
    }
    // The full stop of the sentence is no part of it.
    let name = name.trim_end_matches('.');
    let known = crate::catalog::format(name).is_some()
        || name
            .split(['.', '[', ']'])
            .all(|part| is_field(part) || part.bytes().all(|b| b.is_ascii_digit() || b == b'*'));
    // Beside one of these it is part of a longer word or of the path of a file.
    let joins =
        |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || matches!(c, '/' | '\\'));
    let said =
        between(&[':', ' '], &[':', ' ']) || between(&['f', 'i', 'e', 'l', 'd', ' ', '"'], &['"']);
    let word = name.bytes().all(|byte| byte.is_ascii_alphanumeric());
    known && !joins(before.last()) && !joins(after.first()) && (said || !word)
}

/// `text` with the places and names of `replaced` replaced by their labels, but for the fixed
/// names that `fixed` lets stand.
fn without_places<'a>(text: &'a str, replaced: &Replaced, fixed: Fixed) -> Cow<'a, str> {
    let begins = |folded: char| replaced.begins.contains(&folded);
    if !text.chars().any(|c| begins(fold(c))) {
        return Cow::Borrowed(text);
    }
    let characters: Vec<char> = text.chars().collect();
    let folded: Vec<char> = characters.iter().map(|&c| fold(c)).collect();
    let word = |at: Option<&char>| at.is_some_and(|c| c.is_alphanumeric());
    let mut result = String::with_capacity(text.len());
    let mut index = 0;
    let mut changed = false;
    while index < characters.len() {
        // A label begins with `<`.
        if characters[index] != '<' && !begins(folded[index]) {
            result.push(characters[index]);
            index += 1;
            continue;
        }
        let label = LABELS.iter().find(|label| {
            characters
                .get(index..index + label.chars().count())
                .is_some_and(|part| part.iter().copied().eq(label.chars()))
        });
        if let Some(label) = label {
            result.push_str(label);
            index += label.chars().count();
            continue;
        }
        let at = |needle: &[char]| folded.get(index..index + needle.len()) == Some(needle);
        let place = replaced.places.iter().find(|(place, _)| at(place));
        let name = || {
            let starts = index == 0 || !word(characters.get(index - 1));
            starts
                .then(|| {
                    replaced
                        .names
                        .iter()
                        .find(|(name, _)| at(name) && !word(characters.get(index + name.len())))
                })
                .flatten()
                .filter(|(name, _)| !in_fixed_name(&characters, index, index + name.len(), fixed))
        };
        // The start of a place that a lower layer cut off (the text ends there, or a cut
        // mark follows): the rest of the place is gone, the start still says it.
        let cut = || {
            replaced
                .places
                .iter()
                .filter_map(|(place, label)| {
                    let length = place
                        .iter()
                        .zip(folded.get(index..).unwrap_or_default())
                        .take_while(|(one, other)| one == other)
                        .count();
                    let rest = characters.get(index + length..).unwrap_or_default();
                    let ends = rest.is_empty()
                        || rest.starts_with(&['.', '.', '.'])
                        || rest.starts_with(&['…']);
                    (length > 3 && ends).then_some((length, *label))
                })
                .max_by_key(|(length, _)| *length)
                // The place `data/old` begins as the field `data` does.
                .filter(|(length, _)| !in_fixed_name(&characters, index, index + length, fixed))
        };
        // The longest wins: a cut-off old folder inside the home folder is the old
        // folder, so that no part of it is left over after `<home>`.
        let found = match (place.or_else(name), cut()) {
            (Some((whole, label)), Some((length, cut_label))) => Some(if length > whole.len() {
                (length, cut_label)
            } else {
                (whole.len(), *label)
            }),
            (Some((whole, label)), None) => Some((whole.len(), *label)),
            (None, cut) => cut,
        };
        match found {
            Some((length, label)) => {
                result.push_str(label);
                index += length;
                changed = true;
            }
            None => {
                result.extend(characters.get(index));
                index += 1;
            }
        }
    }
    if changed {
        Cow::Owned(result)
    } else {
        Cow::Borrowed(text)
    }
}

/// `text`, whose places are replaced already, with `words` replaced wherever a path goes on
/// below the label of a folder other than the old and the new one: what the name of a folder
/// next to them shares with a hidden name would tell that name.
///
/// Where a path ends is not written in a text, for a name may hold a space, a comma and more.
/// So it is taken to go on up to a quote or a control character: a word replaced too much
/// costs less than a name shown.
fn without_shared_words<'a>(text: &'a str, words: &[(Vec<char>, &'static str)]) -> Cow<'a, str> {
    // Every label begins with `<`.
    if words.is_empty() || !text.contains('<') {
        return Cow::Borrowed(text);
    }
    let mut result = String::new();
    // How much of `text` is in `result`, and how far it was looked at.
    let (mut copied, mut at) = (0, 0);
    let mut below = false;
    while let Some(character) = text[at..].chars().next() {
        let rest = &text[at..];
        if let Some(label) = LABELS.iter().find(|label| rest.starts_with(**label)) {
            below |= matches!(
                *label,
                "<above the old folder>"
                    | "<above the new folder>"
                    | "<home>"
                    | "<temp>"
                    | "<app data>"
            );
            at += label.len();
        } else if character.is_alphanumeric() {
            let end = rest.find(|c: char| !c.is_alphanumeric());
            let (word, after) = rest.split_at(end.unwrap_or(rest.len()));
            if below && let Some(label) = label_of_word(words, word, after) {
                result.push_str(&text[copied..at]);
                result.push_str(label);
                copied = at + word.len();
            }
            at += word.len();
        } else {
            below &= !matches!(character, '"' | '`') && !character.is_control();
            at += character.len_utf8();
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    result.push_str(&text[copied..]);
    Cow::Owned(result)
}

/// The label of the folder whose name holds `word`. `after` is what follows it in the text:
/// where a lower layer cut the text off there, the start of a word is enough, as with a place.
fn label_of_word(
    words: &[(Vec<char>, &'static str)],
    word: &str,
    after: &str,
) -> Option<&'static str> {
    let word: Vec<char> = word.chars().map(fold).collect();
    let cut = after.is_empty() || after.starts_with("...") || after.starts_with('…');
    let start = cut && word.len() > 3;
    words
        .iter()
        .find(|(hidden, _)| *hidden == word || (start && hidden.starts_with(&word)))
        .map(|(_, label)| *label)
}

/// `value` with every text and every key passed through [`redact`], or [`redact_field`] and
/// [`redact_sentence`] where this crate says something about a field, and with no control
/// character left in a text: the last pass over a file the migration writes about the old
/// files.
pub(crate) fn scrub(value: &mut Value) {
    scrub_under("", value);
}

/// `text` with a space for every control character.
fn without_control(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// [`scrub`] for `value`, which stands under `key`.
fn scrub_under(key: &str, value: &mut Value) {
    match value {
        Value::String(text) => {
            let cleaned = without_control(&match key {
                "field" => redact_field(text),
                "format" | "message" | "reason" | "not_copied" => redact_sentence(text),
                _ => redact(text),
            });
            if cleaned != *text {
                *text = cleaned;
            }
        }
        Value::Array(items) => {
            for item in items {
                scrub_under(key, item);
            }
        }
        Value::Object(map) => {
            let entries = std::mem::take(map);
            for (key, mut inner) in entries {
                scrub_under(&key, &mut inner);
                // A plain key is one this crate gave: those of the old file are texts here.
                let key = if is_plain(&key) {
                    key
                } else {
                    without_control(&redact(&key))
                };
                // Two keys that become one: the second keeps its place under a number.
                let mut free = key.clone();
                let mut number = 2;
                while map.contains_key(&free) {
                    free = format!("{key}#{number}");
                    number += 1;
                }
                map.insert(free, inner);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_the_computer_is_read_from_the_system_where_the_environment_lacks_it() {
        let folder = std::env::temp_dir().join(format!(
            "easylabs-legacy-redact-hostname-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&folder).expect("folder");
        let file = folder.join("hostname");
        std::fs::write(&file, "Werkbank-Qz7\n").expect("file");
        let names = machine_names(&[file.as_path(), &folder.join("missing")]);
        let _ = std::fs::remove_dir_all(&folder);
        assert!(
            names.contains(&("Werkbank-Qz7".to_owned(), "<computer>")),
            "{names:?}"
        );
        let _redaction = Redaction::install_with(&[], &names);
        assert_eq!(
            redact("denied on werkbank-qz7 today"),
            "denied on <computer> today"
        );
    }

    #[test]
    fn redactions_nest_and_the_places_of_this_machine_always_count() {
        let home = machine_places()
            .into_iter()
            .find(|(_, label)| *label == "<home>");
        let outer = Path::new(r"C:\Outer\Project");
        let inner = Path::new(r"D:\Inner\Files");
        {
            let _outer = Redaction::install(&[(outer, "<old folder>")]);
            {
                let _inner = Redaction::install(&[(inner, "<new folder>")]);
                assert_eq!(
                    redact(r"C:\Outer\Project\a and D:\Inner\Files\b"),
                    r"<old folder>\a and <new folder>\b"
                );
            }
            assert_eq!(redact(r"D:\Inner\Files\b"), r"D:\Inner\Files\b");
            assert_eq!(redact(r"C:\Outer\Project\a"), r"<old folder>\a");
        }
        assert_eq!(redact(r"C:\Outer\Project\a"), r"C:\Outer\Project\a");
        if let Some((home, _)) = home {
            let shown = home.join("Dokumente").display().to_string();
            assert!(redact(&shown).starts_with("<home>"), "{shown}");
        }
    }

    #[test]
    fn the_folders_above_the_old_and_the_new_folder_are_replaced_too() {
        // (old folder, new folder, root of a drive, separator)
        let (old, new, root, s) = if cfg!(windows) {
            (r"D:\Alt\Projekt\runs", r"E:\Neu\Projekt", r"D:\", r"\")
        } else {
            ("/srv/alt/projekt/runs", "/mnt/neu/projekt", "/", "/")
        };
        let above_old = old.rsplit_once(s).map(|(above, _)| above).unwrap();
        let above_new = new.rsplit_once(s).map(|(above, _)| above).unwrap();
        let _redaction = Redaction::install(&[
            (Path::new(old), "<old folder>"),
            (Path::new(new), "<new folder>"),
        ]);
        assert_eq!(
            redact(&format!("{old}{s}a.json")),
            format!("<old folder>{s}a.json")
        );
        // A folder next to the old folder, and one two levels up.
        assert_eq!(
            redact(&format!("see {above_old}{s}data{s}train.txt")),
            format!("see <above the old folder>{s}data{s}train.txt")
        );
        let two_up = above_old.rsplit_once(s).map(|(above, _)| above).unwrap();
        assert_eq!(
            redact(&format!("{two_up}{s}Daten")),
            format!("<above the old folder>{s}Daten")
        );
        assert_eq!(
            redact(&format!("{above_new}{s}x")),
            format!("<above the new folder>{s}x")
        );
        // The root of a drive alone says nothing about this machine and stays.
        let elsewhere = format!("{root}Other{s}x");
        assert_eq!(redact(&elsewhere), elsewhere);
        // The folders above a relative path are words any text may hold: not replaced.
        let _relative = Redaction::install(&[(Path::new("projects/old"), "<old folder>")]);
        assert_eq!(redact("projects and more"), "projects and more");
    }

    #[test]
    fn a_folder_next_to_the_old_one_does_not_tell_the_name_they_share() {
        let places = [
            (Path::new("/srv/Meier/Projekt_2"), "<old folder>"),
            (Path::new("/srv/Meier"), "<above the old folder>"),
            (Path::new("/home/someone"), "<home>"),
        ];
        let _redaction = Redaction::install_with(&places, &[]);
        for (text, shown) in [
            // Next to the old folder, in whatever case, further down, below another label.
            (
                "/srv/Meier/altes PROJEKT/a.txt",
                "<above the old folder>/altes <old folder>/a.txt",
            ),
            (
                "/srv/meier/Briefe/Meier-1/a.txt",
                "<above the old folder>/Briefe/<above the old folder>-1/a.txt",
            ),
            ("/home/someone/Projekt/x", "<home>/<old folder>/x"),
            // Cut off by a lower layer.
            (
                r#"the key "/srv/Meier/altes Proj...""#,
                r#"the key "<above the old folder>/altes <old folder>...""#,
            ),
            // Another word stays, and so does a name inside the old folder.
            (
                "/srv/Meier/Projektor/x",
                "<above the old folder>/Projektor/x",
            ),
            ("/srv/Meier/Projekt_2/Projekt/x", "<old folder>/Projekt/x"),
            // Outside of a path, any text may hold the word.
            ("das Projekt Meier", "das Projekt Meier"),
            (
                r#""/home/someone/x" is no Projekt"#,
                r#""<home>/x" is no Projekt"#,
            ),
        ] {
            let once = redact(text).into_owned();
            assert_eq!(once, shown);
            assert_eq!(redact(&once), shown, "replacing twice changes nothing");
        }
    }

    #[test]
    fn a_folder_given_as_one_word_hides_no_word_of_a_text_but_the_folder_in_full() {
        let _redaction = Redaction::install(&[
            (Path::new("count/"), "<old folder>"),
            (Path::new("whole"), "<new folder>"),
        ]);
        let text = "a share of the whole machine; this is the old count";
        assert_eq!(redact(text), text);
        for (name, label) in [("count", "<old folder>"), ("whole", "<new folder>")] {
            let full = std::path::absolute(name).unwrap();
            let full = full.display().to_string();
            assert_eq!(redact(&full), label, "{full}");
        }
    }

    #[test]
    fn a_place_is_replaced_in_every_form_and_only_while_installed() {
        let place = Path::new(r"C:\Users\Someone\Projekt");
        {
            let _redaction = Redaction::install_with(&[(place, "<old folder>")], &[]);
            assert_eq!(
                redact(r"see c:\users\someone\projekt\a.json"),
                r"see <old folder>\a.json"
            );
            assert_eq!(redact("C:/Users/Someone/Projekt/x"), "<old folder>/x");
            assert_eq!(
                redact(r#""C:\\Users\\Someone\\Projekt\\x""#),
                r#""<old folder>\\x""#
            );
            assert_eq!(redact("nothing here"), "nothing here");
        }
        assert_eq!(
            redact(r"C:\Users\Someone\Projekt"),
            r"C:\Users\Someone\Projekt"
        );
    }

    #[test]
    fn the_start_of_a_place_that_was_cut_off_is_replaced_too() {
        let place = Path::new(r"C:\Users\Someone\Projekt");
        let _redaction = Redaction::install_with(&[(place, "<old folder>")], &[]);
        assert_eq!(
            redact(r#"duplicate key "C:\Users\Some...""#),
            r#"duplicate key "<old folder>...""#
        );
        assert_eq!(redact(r"cut at C:\Users\Someo"), "cut at <old folder>");
        assert_eq!(redact(r"C:\Users\Som… more"), "<old folder>… more");
        // Cut off inside a longer place than the home folder it lies in: all of it goes.
        let home = Path::new(r"C:\Users\Someone");
        let _both = Redaction::install_with(&[(place, "<old folder>"), (home, "<home>")], &[]);
        assert_eq!(
            redact(r"key C:\Users\Someone\Proj..."),
            "key <old folder>..."
        );
        assert_eq!(redact(r"in C:\Users\Someone\x"), r"in <home>\x");
        // Not at a cut: a start alone is no place.
        assert_eq!(redact(r"C:\Users\Other"), r"C:\Users\Other");
    }

    #[test]
    fn letters_beyond_ascii_are_compared_without_case() {
        let place = Path::new(r"C:\Users\Jürgen\Übungen");
        let _redaction = Redaction::install_with(&[(place, "<old folder>")], &[]);
        assert_eq!(
            redact(r"in C:\USERS\JÜRGEN\ÜBUNGEN\x"),
            r"in <old folder>\x"
        );
        assert_eq!(redact(r"c:\users\jürgen\übungen"), "<old folder>");
    }

    #[test]
    fn names_of_the_user_and_the_computer_are_replaced_as_words_of_their_own() {
        let names = [
            ("Quentin".to_owned(), "<user>"),
            ("WORKSTATION-7".to_owned(), "<computer>"),
            ("ab".to_owned(), "<user>"),
        ];
        let _redaction = Redaction::install_with(&[], &names);
        assert_eq!(
            redact(r"denied for workstation-7\QUENTIN"),
            r"denied for <computer>\<user>"
        );
        assert_eq!(redact("Quentins notes, ab"), "Quentins notes, ab");
        // Replacing twice changes nothing.
        let once = redact("Quentin <user> <home>").into_owned();
        assert_eq!(redact(&once), once);
    }

    /// Checks each text with what `clean` makes of it.
    fn check(clean: fn(&str) -> Cow<'_, str>, texts: &[(&str, &str)]) {
        for (text, shown) in texts {
            assert_eq!(clean(text), *shown, "{text}");
            assert_eq!(clean(shown), *shown, "replacing twice changes nothing");
        }
    }

    #[test]
    fn a_fixed_name_with_the_name_of_the_user_in_it_stays_where_a_field_is_named() {
        let names = [("runner".to_owned(), "<user>")];
        let _redaction = Redaction::install_with(&[], &names);
        check(
            redact_field,
            &[
                ("runner_sha256", "runner_sha256"),
                ("payload.runner_sha256", "payload.runner_sha256"),
                (
                    "traces/a.jsonl: line 2.runner_sha256",
                    "traces/a.jsonl: line 2.runner_sha256",
                ),
                // Somebody gave this key.
                ("payload.runner_notes", "payload.<user>_notes"),
            ],
        );
        check(
            redact_sentence,
            &[
                (
                    "the checksum in runner_sha256 does not match its content",
                    "the checksum in runner_sha256 does not match its content",
                ),
                (
                    "the file is damaged: payload.runner_sha256: expected a text",
                    "the file is damaged: payload.runner_sha256: expected a text",
                ),
                (
                    "only the copy original/runner_sha256.json keeps it",
                    "only the copy original/<user>_sha256.json keeps it",
                ),
                ("read by runner", "read by <user>"),
            ],
        );
        check(
            redact_key,
            &[
                ("runner_sha256", "runner_sha256"),
                ("runner_notes", "<user>_notes"),
            ],
        );
        // A value, or the name of a file.
        check(redact, &[("runner_sha256", "<user>_sha256")]);
    }

    #[test]
    fn a_fixed_name_of_one_word_stays_where_a_field_is_named() {
        let names = [("graph".to_owned(), "<user>")];
        let _redaction = Redaction::install_with(&[], &names);
        check(
            redact_field,
            &[
                ("graph", "graph"),
                ("graph.nodes[0].my-own", "graph.nodes[0].my-own"),
                ("nodes[0].my-own.graph", "nodes[0].my-own.graph"),
                ("recipes/a.json: graph", "recipes/a.json: graph"),
                ("graphs/graph.json: nodes", "graphs/<user>.json: nodes"),
                ("files[\"graph.json\"]", "files[\"<user>.json\"]"),
                ("(graph.json)", "(<user>.json)"),
            ],
        );
        check(
            redact_sentence,
            &[
                (
                    "the text job file is damaged: graph: expected an object",
                    "the text job file is damaged: graph: expected an object",
                ),
                (
                    "the top field \"graph\" appears twice",
                    "the top field \"graph\" appears twice",
                ),
                (
                    "an easylabs-graph-sgd-recipe-v1 file or classic-graph-v0.1-v0.2.",
                    "an easylabs-graph-sgd-recipe-v1 file or classic-graph-v0.1-v0.2.",
                ),
                // Here it may be the name.
                ("read by graph", "read by <user>"),
                ("graph: access denied", "<user>: access denied"),
                ("graph.json is not listed", "<user>.json is not listed"),
                (
                    "only original/training.graph keeps it",
                    "only original/training.<user> keeps it",
                ),
            ],
        );
        check(redact, &[("graph", "<user>")]);
    }

    #[test]
    fn a_field_is_not_taken_for_the_start_of_a_place_that_was_cut_off() {
        let place = Path::new("data/old");
        let _redaction = Redaction::install_with(&[(place, "<old folder>")], &[]);
        check(
            redact_field,
            &[
                ("metadata", "metadata"),
                ("training.data", "training.data"),
                ("files[\"data/old/a.txt\"]", "files[\"<old folder>/a.txt\"]"),
            ],
        );
    }

    #[test]
    fn places_and_names_with_different_first_characters_are_all_replaced() {
        let places = [
            (Path::new(r"C:\Eins\Zwei"), "<old folder>"),
            (Path::new(r"\\Server\Freigabe"), "<new folder>"),
        ];
        let names = [
            ("Änne".to_owned(), "<user>"),
            ("Werkbank".to_owned(), "<computer>"),
        ];
        let _redaction = Redaction::install_with(&places, &names);
        assert_eq!(
            redact(r"c:\eins\ZWEI\x, \\SERVER\freigabe\y, ÄNNE on werkbank; <home>"),
            r"<old folder>\x, <new folder>\y, <user> on <computer>; <home>"
        );
    }

    #[test]
    fn the_last_pass_reaches_every_text_and_key() {
        let place = Path::new(r"C:\Users\Someone\Old");
        let _redaction = Redaction::install_with(&[(place, "<old folder>")], &[]);
        let mut value = serde_json::json!({
            r"C:\Users\Someone\Old\a": [r"see C:/Users/Someone/Old/b", "line\nbreak"],
            "<old folder>\\a": 1
        });
        scrub(&mut value);
        let text = value.to_string();
        assert!(!text.to_lowercase().contains("someone"), "{text}");
        assert!(!text.contains("\\n"), "{text}");
        assert_eq!(value.as_object().unwrap().len(), 2, "{text}");
    }

    #[test]
    fn the_last_pass_keeps_a_fixed_name_only_where_it_names_a_field() {
        let names = [("graph".to_owned(), "<user>")];
        let _redaction = Redaction::install_with(&[], &names);
        let mut value = serde_json::json!({
            "format": "easylabs-graph-sgd-recipe-v1",
            "graph": "graph",
            "my graph": 1,
            "lost": [{
                "field": "training.graph",
                "value": "{\"graph\":1}",
                "reason": "nodes: graph: expected a text"
            }]
        });
        scrub(&mut value);
        let shown = serde_json::json!({
            "format": "easylabs-graph-sgd-recipe-v1",
            "graph": "<user>",
            "my <user>": 1,
            "lost": [{
                "field": "training.graph",
                "value": "{\"<user>\":1}",
                "reason": "nodes: graph: expected a text"
            }]
        });
        assert_eq!(value, shown);
    }
}
