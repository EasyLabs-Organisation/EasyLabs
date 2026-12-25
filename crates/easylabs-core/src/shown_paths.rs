//! Paths in messages. A message names a path the way the user wrote it, or relative to
//! the project; never silently as the machine resolved it, because the folders of a
//! machine hold the name of its user and messages end up in reports and screenshots.
//!
//! The core works with folders as the file system resolved them. Before a message leaves
//! it, every way such a folder may be written in it is replaced by the name the user knows,
//! in the whole text as it was made, where it can: before it is cleaned of hidden characters
//! and before it is shortened ([`KnownFolders::name`]).
//!
//! Where a text was cleaned or shortened before it reached a place that knows the folders,
//! naming finds the folders in what was made of it all the same: a character that hides
//! itself, written `?` by [`clean_text`](crate::clean_text) or as an escape `\u{…}` by
//! [`easylabs_ir::printable`], is passed over like the character itself; a folder cut off
//! by the mark of a shortened text (`...`) is named by the part of it that is left, at the
//! end of a text and at the front of one whose start was cut off.
//!
//! # Naming reads text, never the disk
//!
//! A message holds text from anywhere: a file of a project, a worker, a library that
//! quotes a path. Naming never opens, resolves or looks at a path written in a message: a
//! path in a file of a downloaded project could name a pipe, a device or a share on another
//! machine, and looking at it would let the file decide what the program touches. The file
//! system is asked only about the known folders themselves, when they are added
//! ([`KnownFolders::with`]): there every way of writing them is worked out once, their
//! short names included.
//!
//! # How a folder is found
//!
//! A known folder is found wherever its names stand in a text, however the text writes
//! them:
//!
//! - in any case of its letters, with either separator, with a separator doubled or
//!   repeated (as JSON and `{:?}` write them), with `.` steps between its names, with
//!   characters in between that hide themselves;
//! - with or without the prefix Windows puts in front of resolved paths, as given, made
//!   whole, resolved and by its short names;
//! - through any root: a folder of at least two names below its root is also found where
//!   those names follow a separator, so that a share of the drive (`\\localhost\C$\`) or a
//!   device path leads to it as well; the path is named from its own root on;
//! - with `..` steps in the path, which are taken back in the text before it is searched;
//! - followed by anything that does not continue its last name: the end of a sentence, a
//!   quote, a `!` or `=`. A folder whose name only begins like a known one (`lab2`,
//!   `lab.old` for `lab`) is a folder of its own and is left alone.

use crate::text::SHORTENED;
use std::path::{Path, PathBuf};

/// The prefixes Windows puts in front of a resolved path: for a share, then for a drive.
const VERBATIM_SHARE: &str = r"\\?\UNC\";
const VERBATIM: &str = r"\\?\";

/// How the settings folder is named in a message.
pub const SETTINGS_FOLDER: &str = "<settings folder>";
/// How the folder of the worker program is named in a message.
pub const PROGRAM_FOLDER: &str = "<program folder>";
/// How the folder of the user is named in a message.
pub const USER_FOLDER: &str = "~";
/// How the folder for temporary files is named in a message.
pub const TEMP_FOLDER: &str = "<temporary folder>";

/// The fewest characters of the rest of a folder after the mark of a cut that are taken for
/// the folder.
const MIN_CUT_REST: usize = 3;

/// The most names of one folder whose short names are written in every combination with
/// the long names of the others; for a folder with more, each alone and all together.
#[cfg(windows)]
const MAX_SHORT_COMBINED: usize = 4;

/// One way of writing a known folder, as it is compared with a text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Form {
    /// The folder as [`folded`]: in small letters, with `/` for every run of separators and
    /// without the characters that hide themselves.
    text: String,
    /// How many bytes of `text` a start of it that the mark of a cut ends must hold to be
    /// taken for the folder: up to the first character of its second name below the root.
    cut_text: Option<usize>,
    /// The names below its root as [`folded`], if there are at least two of them: they are
    /// also found after the separator of any other root.
    below_root: Option<String>,
    /// How many bytes of `below_root` a start of it that the mark of a cut ends must hold.
    cut_below: Option<usize>,
    /// The name the folder gets in a message.
    shown: String,
}

/// The folders a message must not name, each with the name it is given instead.
#[derive(Debug, Clone, Default)]
pub struct KnownFolders {
    /// Every way each folder may be written, the longest first, so that no form hides a
    /// longer one and a folder inside another keeps its own name. Of two folders written
    /// the same way, the one added later wins.
    forms: Vec<Form>,
    /// Every character a form begins with, from its own root and below it, each once: no
    /// folder begins at another character of a text, and nearly all of a text are others.
    begins: Vec<char>,
}

impl KnownFolders {
    /// The folders of the machine: the settings folder `settings`, the folder of the worker
    /// program `program`, the folder of the user and the folder for temporary files.
    pub fn of_machine(settings: &Path, program: &Path) -> Self {
        let mut folders = Self::default().with(&std::env::temp_dir(), TEMP_FOLDER);
        for variable in ["HOME", "USERPROFILE"] {
            if let Some(home) = std::env::var_os(variable).filter(|home| !home.is_empty()) {
                folders = folders.with(Path::new(&home), USER_FOLDER);
            }
        }
        if let Some(parent) = program
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            folders = folders.with(parent, PROGRAM_FOLDER);
        }
        folders.with(settings, SETTINGS_FOLDER)
    }

    /// These folders and `folder`, named `shown`; with `"."`, paths inside it are written
    /// relative to it. Where `folder` is written as one of these folders is, it is named
    /// `shown`.
    ///
    /// `folder` is a folder the program or its user chose, never text from a message or a
    /// file: this is the one place where the file system is asked how a folder may be
    /// written.
    #[must_use]
    pub fn with(&self, folder: &Path, shown: &str) -> Self {
        self.joined(written_forms(folder), shown)
    }

    /// These folders and a folder as `written` in a message, named `shown`: for a folder
    /// that a message already names in a way of its own ([`Core::given`](crate::Core::given)).
    #[must_use]
    pub fn with_written(&self, written: &str, shown: &str) -> Self {
        self.joined(vec![written.to_owned()], shown)
    }

    /// These folders and the ways `written` of writing another one, named `shown`. Forms
    /// shorter than three characters (a bare `C:` or `/`) are left out: they name no folder
    /// of a user.
    fn joined(&self, written: Vec<String>, shown: &str) -> Self {
        let mut forms: Vec<Form> = Vec::new();
        for written in written {
            let form = Form::new(&written, shown);
            if form.text.chars().count() >= 3 && !forms.iter().any(|known| known.text == form.text)
            {
                forms.push(form);
            }
        }
        for form in &self.forms {
            if !forms.iter().any(|known| known.text == form.text) {
                forms.push(form.clone());
            }
        }
        forms.sort_by(|a, b| {
            b.text
                .len()
                .cmp(&a.text.len())
                .then_with(|| a.text.cmp(&b.text))
        });
        let mut begins: Vec<char> = forms
            .iter()
            .flat_map(|form| [Some(&form.text), form.below_root.as_ref()])
            .flatten()
            .filter_map(|written| written.chars().next())
            .collect();
        begins.sort_unstable();
        begins.dedup();
        Self { forms, begins }
    }

    /// `text` with every way of writing each folder replaced by its name. A folder inside
    /// another is named first, so that it keeps its own name. The text is neither cleaned
    /// nor shortened here: name first, then clean, then shorten. Only the text is read.
    pub fn name(&self, text: &str) -> String {
        if self.forms.is_empty() {
            return text.to_owned();
        }
        let text = self.steps_taken_back(text);
        self.replace_forms(&text, 0, String::new())
    }

    /// The end of the rest of a folder that stands at byte `at` of `text`, right after the
    /// mark of a cut, with the folder: at least [`MIN_CUT_REST`] characters of the end of
    /// one of its forms, up to the end of a name. Of several, the one that reaches furthest.
    fn rest_after_cut(&self, text: &str, at: usize) -> Option<(usize, &Form)> {
        let mut best: Option<(usize, &Form)> = None;
        for form in &self.forms {
            let end = form
                .text
                .char_indices()
                .skip(1)
                .map(|(start, _)| &form.text[start..])
                .take_while(|rest| rest.chars().count() >= MIN_CUT_REST)
                .find_map(|rest| matched(text, at, rest).filter(|&end| ends_a_name(text, end)));
            if let Some(end) = end
                && best.is_none_or(|(known, _)| end > known)
            {
                best = Some((end, form));
            }
        }
        best
    }

    /// Whether `text` still names one of the folders in a way [`Self::name`] finds.
    pub fn reveals(&self, text: &str) -> bool {
        self.name(text) != text
    }

    /// `text` with the `..` steps of each path in it taken back, where that leads into a
    /// known folder: `C:\Users\x\..\someone` is written `C:\Users\someone` then. A path
    /// that leads into none stays as it was written.
    fn steps_taken_back(&self, text: &str) -> String {
        if !text.contains("..") {
            return text.to_owned();
        }
        let mut result = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = path_start(rest) {
            let end = rest[start..]
                .find(ends_a_path)
                .map_or(rest.len(), |length| start + length);
            let path = &rest[start..end];
            result.push_str(&rest[..start]);
            match without_steps_back(path) {
                Some(plain) if self.replace_forms(&plain, 0, String::new()) != plain => {
                    result.push_str(&plain);
                }
                _ => result.push_str(path),
            }
            rest = &rest[end..];
        }
        result.push_str(rest);
        result
    }

    /// `text` from byte `from` on with every form replaced by its name wherever it stands
    /// on the boundaries of a name, in one pass, appended to `result`: a name put in is not
    /// looked at again, and at each place the longest form that stands there is taken. A
    /// path inside a folder keeps what follows it; with the name `"."` it is written
    /// relative to the folder (`runs/r1` instead of `./runs/r1`).
    fn replace_forms(&self, text: &str, from: usize, mut result: String) -> String {
        let mut copied = from;
        let mut at = from;
        'text: while let Some(character) = text[at..].chars().next() {
            // The rest of a folder whose start was cut off.
            if text[..at].ends_with(SHORTENED)
                && let Some((end, form)) = self.rest_after_cut(text, at)
            {
                result.push_str(&text[copied..at]);
                at = put_name(text, end, &form.shown, &mut result);
                copied = at;
                continue;
            }
            let folded = fold(character);
            if !self.begins.contains(&folded) {
                at += character.len_utf8();
                continue;
            }
            let starts_a_name = !letter_before(text, at);
            let after_separator = separator_before(text, at);
            for form in &self.forms {
                // Through its own root, where a name may begin.
                let rooted = (starts_a_name && form.text.starts_with(folded))
                    .then(|| reach(text, at, &form.text, form.cut_text))
                    .flatten();
                // Through any other root, right after one of its separators.
                let through_any = || {
                    let below = form.below_root.as_deref()?;
                    (after_separator && below.starts_with(folded))
                        .then(|| reach(text, at, below, form.cut_below))
                        .flatten()
                };
                let (start, end) = if let Some(end) = rooted {
                    (at, end)
                } else if let Some(end) = through_any() {
                    (path_begins(text, at).max(copied), end)
                } else {
                    continue;
                };
                result.push_str(&text[copied..start]);
                at = put_name(text, end, &form.shown, &mut result);
                copied = at;
                continue 'text;
            }
            at += character.len_utf8();
        }
        result.push_str(&text[copied..]);
        result
    }
}

impl Form {
    /// The form of the folder `written`, named `shown`.
    fn new(written: &str, shown: &str) -> Self {
        let text = folded(written);
        let below_root = root_end(written)
            .map(|end| folded(written[end..].trim_start_matches(is_separator)))
            .filter(|below| below.split('/').filter(|name| !name.is_empty()).count() >= 2)
            .filter(|below| text.ends_with(below.as_str()));
        // A start of the names below the root, up to the first character of the second one.
        let cut_below = below_root
            .as_deref()
            .and_then(|below| below.find('/'))
            .map(|separator| separator + 2);
        let cut_text = below_root
            .as_deref()
            .zip(cut_below)
            .map(|(below, cut)| text.len() - below.len() + cut);
        Self {
            text,
            cut_text,
            below_root,
            cut_below,
            shown: shown.to_owned(),
        }
    }
}

/// Appends the name `shown` of a folder that ends at byte `end` of `text` to `result`, and
/// returns where the text goes on. With the name `"."` a path inside the folder is written
/// relative to it: the separators after the folder are left out, and so is the name.
fn put_name(text: &str, end: usize, shown: &str, result: &mut String) -> usize {
    if shown == "."
        && let Some(after) = separators(text, end)
    {
        return after;
    }
    result.push_str(shown);
    end
}

/// `written` as a form is compared with a text: in small letters ([`fold`]), every run of
/// separators one `/`, without the characters that are passed over ([`passed_over`]) and
/// without a separator at its end.
fn folded(written: &str) -> String {
    let mut text = String::with_capacity(written.len());
    for character in written.chars() {
        if passed_over(character) {
            continue;
        }
        let character = fold(character);
        if character == '/' && text.ends_with('/') {
            continue;
        }
        text.push(character);
    }
    while text.len() > 1 && text.ends_with('/') {
        text.pop();
    }
    text
}

/// Where the names below the root of the folder `written` begin, if it is written from a
/// root: after the drive (`C:\`), after the machine and share of a share (`\\server\share\`),
/// after a prefix of a resolved or device path with its drive or share (`\\?\C:\`,
/// `\\.\C:\`, `\\?\UNC\server\share\`), after the first separator of any other path.
fn root_end(written: &str) -> Option<usize> {
    let bytes = written.as_bytes();
    let separator = |at: usize| matches!(bytes.get(at), Some(b'\\' | b'/'));
    let drive = |at: usize| {
        bytes.get(at).is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(at + 1) == Some(&b':')
            && separator(at + 2)
    };
    // The byte after the separator that ends the name at byte `at`.
    let past_name = |at: usize| {
        (at..bytes.len())
            .find(|&end| separator(end))
            .map(|end| end + 1)
    };
    if separator(0) && separator(1) {
        if matches!(bytes.get(2), Some(b'?' | b'.')) && separator(3) {
            if drive(4) {
                return Some(7);
            }
            let unc = written
                .get(4..7)
                .is_some_and(|unc| unc.eq_ignore_ascii_case("unc"));
            return (unc && separator(7))
                .then(|| past_name(8).and_then(past_name))
                .flatten();
        }
        return past_name(2).and_then(past_name);
    }
    if drive(0) {
        return Some(3);
    }
    separator(0).then_some(1)
}

/// `character` as it is compared with the name of a folder: in small letters, and with `/`
/// for either separator.
fn fold(character: char) -> char {
    if character == '\\' {
        return '/';
    }
    if character.is_ascii() {
        return character.to_ascii_lowercase();
    }
    let mut lower = character.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => character,
    }
}

/// Whether `character` separates the names of a path.
fn is_separator(character: char) -> bool {
    matches!(character, '\\' | '/')
}

/// Whether `character` is passed over where a folder is looked for in a text: a character
/// that hides itself ([`easylabs_ir::is_hidden`]) and neither breaks nor spaces the text.
fn passed_over(character: char) -> bool {
    easylabs_ir::is_hidden(character) && !character.is_whitespace()
}

/// Byte `at` of `text`, or the first byte after it whose character is not passed over,
/// neither itself nor written as an escape ([`hidden_escape`]).
fn visible_from(text: &str, mut at: usize) -> usize {
    loop {
        let rest = &text[at..];
        match rest.chars().next() {
            Some(character) if passed_over(character) => at += character.len_utf8(),
            Some('\\') => match hidden_escape(rest) {
                Some(length) => at += length,
                None => return at,
            },
            _ => return at,
        }
    }
}

/// The length of the escape at the start of `text` if it writes a character that is passed
/// over, as [`easylabs_ir::printable`] writes one: `\u{200b}`.
fn hidden_escape(text: &str) -> Option<usize> {
    let inner = text.strip_prefix("\\u{")?;
    let close = inner.find('}')?;
    let digits = &inner[..close];
    if digits.is_empty() || digits.len() > 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let code = u32::from_str_radix(digits, 16).ok()?;
    char::from_u32(code).filter(|character| passed_over(*character))?;
    Some("\\u{".len() + close + 1)
}

/// The last character before byte `at` of `text` that is not passed over.
fn visible_before(text: &str, at: usize) -> Option<char> {
    text[..at]
        .chars()
        .rev()
        .find(|character| !passed_over(*character))
}

/// Whether a letter or digit stands right before byte `at` of `text`: then no name begins
/// there.
fn letter_before(text: &str, at: usize) -> bool {
    visible_before(text, at).is_some_and(char::is_alphanumeric)
}

/// Whether a separator stands right before byte `at` of `text`.
fn separator_before(text: &str, at: usize) -> bool {
    visible_before(text, at).is_some_and(is_separator)
}

/// Whether the name of a folder that ends at byte `end` of `text` ends there: neither a
/// letter or digit continues it, nor a `.`, `-` or `_` followed by one (`lab.old`, `lab-2`).
fn ends_a_name(text: &str, end: usize) -> bool {
    let at = visible_from(text, end);
    match text[at..].chars().next() {
        None => true,
        Some(next) if next.is_alphanumeric() => false,
        Some('.' | '-' | '_') => {
            let after = visible_from(text, at + 1);
            !text[after..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric)
        }
        Some(_) => true,
    }
}

/// Where the separators at byte `at` of `text` end, with the `.` steps between them, if a
/// separator stands there: `\\`, `/./` and `\.\\` each separate two names once.
fn separators(text: &str, at: usize) -> Option<usize> {
    let mut at = visible_from(text, at);
    if !text[at..].starts_with(is_separator) {
        return None;
    }
    loop {
        at = visible_from(text, at);
        match text[at..].chars().next() {
            Some(character) if is_separator(character) => at += 1,
            Some('.') => {
                let after = visible_from(text, at + 1);
                if text[after..].starts_with(is_separator) {
                    at = after;
                } else {
                    return Some(at);
                }
            }
            _ => return Some(at),
        }
    }
}

/// How far the form `form` stands at byte `at` of `text`: the byte of `text` after the
/// longest start of the form that stands there, and the length of that start in the form.
/// Letters are compared by [`fold`], every `/` of the form is a run of separators in the
/// text ([`separators`]), and the characters of the text that are passed over are left out,
/// and so is a `?` that cleaning put in the place of one.
fn matched_start(text: &str, at: usize, form: &str) -> (usize, usize) {
    let mut at = at;
    for (index, wanted) in form.char_indices() {
        if wanted == '/' {
            match separators(text, at) {
                Some(after) => at = after,
                None => return (at, index),
            }
            continue;
        }
        let mut next = visible_from(text, at);
        if wanted != '?' {
            while text[next..].starts_with('?') {
                next = visible_from(text, next + 1);
            }
        }
        match text[next..].chars().next() {
            Some(found) if fold(found) == wanted => at = next + found.len_utf8(),
            _ => return (at, index),
        }
    }
    (at, form.len())
}

/// The byte of `text` after the form `form` if all of it stands at byte `at`
/// ([`matched_start`]).
fn matched(text: &str, at: usize, form: &str) -> Option<usize> {
    let (end, length) = matched_start(text, at, form);
    (length == form.len()).then_some(end)
}

/// The byte of `text` after the form `form` if it stands at byte `at` up to the end of a
/// name ([`ends_a_name`]), or after a start of it of at least `cut` bytes that the mark of
/// a cut follows.
fn reach(text: &str, at: usize, form: &str, cut: Option<usize>) -> Option<usize> {
    let (end, length) = matched_start(text, at, form);
    if length == form.len() {
        return ends_a_name(text, end).then_some(end);
    }
    let cut = cut?;
    (length >= cut && text[end..].starts_with(SHORTENED)).then_some(end)
}

/// Where the path whose name stands at byte `at` of `text` begins: at the first root in
/// front of it in the same path (a share, device or resolved prefix `\\`, or a drive), or
/// at `at` if there is none.
fn path_begins(text: &str, at: usize) -> usize {
    let word = text[..at]
        .char_indices()
        .rev()
        .find(|(_, character)| {
            ends_a_path(*character) || character.is_whitespace() || matches!(character, '=' | '(')
        })
        .map_or(0, |(found, character)| found + character.len_utf8());
    let bytes = text.as_bytes();
    (word..at)
        .find(|&start| {
            let share = bytes[start] == b'\\' && bytes.get(start + 1) == Some(&b'\\');
            let drive = bytes[start].is_ascii_alphabetic()
                && bytes.get(start + 1) == Some(&b':')
                && matches!(bytes.get(start + 2), Some(b'\\' | b'/'));
            share || drive
        })
        .unwrap_or(at)
}

/// Where the next path written from a root starts in `text`: a drive (`C:\`, `C:/`), a
/// share or verbatim prefix (`\\`), or a `/` at the start of a word.
fn path_start(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    (0..bytes.len()).find(|&at| {
        let before = at.checked_sub(1).map(|before| bytes[before]);
        let drive = bytes[at].is_ascii_alphabetic()
            && bytes.get(at + 1) == Some(&b':')
            && matches!(bytes.get(at + 2), Some(b'\\' | b'/'))
            && !before.is_some_and(|before| before.is_ascii_alphanumeric());
        let share = bytes[at] == b'\\' && bytes.get(at + 1) == Some(&b'\\');
        let root = bytes[at] == b'/'
            && before.is_none_or(|before| {
                before.is_ascii_whitespace() || matches!(before, b'"' | b'\'' | b'(' | b'=')
            });
        drive || share || root
    })
}

/// Whether `character` ends a path in a message: a quote, a line break or a character a
/// path of a file system cannot hold.
fn ends_a_path(character: char) -> bool {
    matches!(
        character,
        '"' | '\'' | '`' | '<' | '>' | '|' | '*' | '\n' | '\r' | '\t'
    ) || character.is_control()
}

/// `path`, written from a root, with its `..` steps taken back as text, if it has any: a
/// `..` takes back the name before it, never the root. Up to the last `..` the names are
/// joined by the first separator the path uses; what follows stays as it is written.
/// Nothing is looked up on the disk.
fn without_steps_back(path: &str) -> Option<String> {
    let separator = path.chars().find(|character| is_separator(*character))?;
    let lead = path.len() - path.trim_start_matches(is_separator).len();
    let body = &path[lead..];
    let mut names: Vec<(usize, &str)> = Vec::new();
    let mut start = 0;
    for (at, character) in body.char_indices() {
        if is_separator(character) {
            names.push((start, &body[start..at]));
            start = at + 1;
        }
    }
    names.push((start, &body[start..]));
    let last_step = names.iter().rposition(|(_, name)| *name == "..")?;
    let cut = names[last_step].0 + 2;
    let names: Vec<&str> = names[..=last_step]
        .iter()
        .map(|(_, name)| *name)
        .filter(|name| !name.is_empty())
        .collect();
    let is_drive = |name: &str| {
        let bytes = name.as_bytes();
        bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
    };
    let root = match (lead, names.as_slice()) {
        (0, [drive, ..]) if is_drive(drive) => 1,
        (2.., ["?", unc, _, _, ..]) if unc.eq_ignore_ascii_case("unc") => 4,
        (2.., ["?" | ".", drive, ..]) if is_drive(drive) => 2,
        (2.., [_, _, ..]) => 2,
        (1, _) => 0,
        _ => return None,
    };
    let mut kept: Vec<&str> = Vec::new();
    for (index, name) in names.iter().enumerate() {
        match *name {
            ".." if index >= root => {
                if kept.len() > root {
                    kept.pop();
                }
            }
            "." if index >= root => {}
            other => kept.push(other),
        }
    }
    let mut plain: String = std::iter::repeat_n(separator, lead).collect();
    plain.push_str(&kept.join(&separator.to_string()));
    plain.push_str(&body[cut..]);
    Some(plain)
}

/// Every way `folder` may be written in a message: as given, made whole, as the file system
/// resolved it and by its short names; each with and without the prefix Windows puts in
/// front of resolved paths.
fn written_forms(folder: &Path) -> Vec<String> {
    let mut paths: Vec<PathBuf> = vec![folder.to_owned()];
    if let Ok(whole) = std::path::absolute(folder) {
        paths.push(whole);
    }
    if let Ok(resolved) = std::fs::canonicalize(folder) {
        paths.extend(short_forms(&resolved));
        paths.push(resolved);
    }
    let mut forms: Vec<String> = Vec::new();
    for path in paths {
        let text = path.display().to_string();
        let text = text.trim_end_matches(['\\', '/']).to_owned();
        let mut plain = vec![text.clone()];
        if let Some(share) = text.strip_prefix(VERBATIM_SHARE) {
            plain.push(format!(r"\\{share}"));
        } else if let Some(drive) = text.strip_prefix(VERBATIM) {
            plain.push(drive.to_owned());
        } else if let Some(share) = text.strip_prefix(r"\\") {
            plain.push(format!("{VERBATIM_SHARE}{share}"));
        } else if text.as_bytes().get(1) == Some(&b':') {
            plain.push(format!("{VERBATIM}{text}"));
        }
        for form in plain {
            if !forms.contains(&form) {
                forms.push(form);
            }
        }
    }
    forms
}

/// The ways of writing the resolved folder `resolved` with short names (`PROGRA~1`): the
/// names that have one by their short names, in every combination with the long names of
/// the others ([`MAX_SHORT_COMBINED`]). Which short name a name has is found by asking the
/// file system about the first ones Windows gives, in the folder above it.
#[cfg(windows)]
fn short_forms(resolved: &Path) -> Vec<PathBuf> {
    let text = resolved.display().to_string();
    let plain = text.strip_prefix(VERBATIM).unwrap_or(&text);
    if plain.starts_with("UNC\\") {
        return Vec::new();
    }
    let mut parts = plain.split('\\').filter(|part| !part.is_empty());
    let Some(drive) = parts.next() else {
        return Vec::new();
    };
    let names: Vec<&str> = parts.collect();
    let mut parent = PathBuf::from(format!("{drive}\\"));
    let mut short: Vec<Option<String>> = Vec::new();
    for name in &names {
        let own = parent.join(name);
        let alias = std::fs::canonicalize(&own).ok().and_then(|target| {
            short_candidates(name).into_iter().find(|candidate| {
                std::fs::canonicalize(parent.join(candidate)).is_ok_and(|found| found == target)
            })
        });
        short.push(alias);
        parent = own;
    }
    let having: Vec<usize> = (0..names.len())
        .filter(|&index| short[index].is_some())
        .collect();
    let choices: Vec<Vec<usize>> = if having.len() <= MAX_SHORT_COMBINED {
        (1..(1_usize << having.len()))
            .map(|mask| {
                (0..having.len())
                    .filter(|bit| mask & (1 << bit) != 0)
                    .map(|bit| having[bit])
                    .collect()
            })
            .collect()
    } else {
        having
            .iter()
            .map(|&index| vec![index])
            .chain(std::iter::once(having.clone()))
            .collect()
    };
    choices
        .into_iter()
        .map(|chosen| {
            let mut path = PathBuf::from(format!("{drive}\\"));
            for (index, name) in names.iter().enumerate() {
                match short[index].as_ref().filter(|_| chosen.contains(&index)) {
                    Some(alias) => path.push(alias),
                    None => path.push(name),
                }
            }
            path
        })
        .collect()
}

#[cfg(not(windows))]
fn short_forms(_resolved: &Path) -> Vec<PathBuf> {
    Vec::new()
}

/// The short names Windows gives the name `name` first: the first six characters it keeps,
/// `~1` to `~9`, and the first three of the extension. None if `name` fits a short name
/// itself, so that it has none of its own.
#[cfg(windows)]
fn short_candidates(name: &str) -> Vec<String> {
    let allowed = |character: char| {
        character.is_ascii_alphanumeric() || "!#$%&'()-@^_`{}~".contains(character)
    };
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, extension),
        _ => (name, ""),
    };
    let fits = stem.chars().count() <= 8
        && extension.chars().count() <= 3
        && stem.chars().all(allowed)
        && extension.chars().all(allowed);
    if fits {
        return Vec::new();
    }
    let keep = |part: &str, count: usize| -> String {
        part.chars()
            .filter(|character| *character != ' ' && *character != '.')
            .map(|character| {
                if allowed(character) {
                    character.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .take(count)
            .collect()
    };
    let (stem, extension) = (keep(stem, 6), keep(extension, 3));
    if stem.is_empty() {
        return Vec::new();
    }
    (1..=9)
        .map(|number| {
            if extension.is_empty() {
                format!("{stem}~{number}")
            } else {
                format!("{stem}~{number}.{extension}")
            }
        })
        .collect()
}

/// `text` with every way of writing `folder` replaced by `shown`. A path inside the folder
/// keeps what follows the folder; with `shown` = `"."` it is written relative to the folder
/// (`runs/r1` instead of `./runs/r1`). A longer folder name that only begins like `folder`
/// is left alone. The folder is found in any case of its letters and with either separator.
pub fn name_folder(text: &str, folder: &Path, shown: &str) -> String {
    KnownFolders::default().with(folder, shown).name(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_named_as_shown_in_every_way_it_may_be_written() {
        let folder = Path::new(r"C:\Users\someone\lab");
        let text = r#"reading "\\?\C:\Users\someone\lab\runs\r1" and "C:/Users/someone/lab/data" and "C:\Users\someone\lab" and C:\Users\someone\lab2"#;
        assert_eq!(
            name_folder(text, folder, "."),
            r#"reading "runs\r1" and "data" and "." and C:\Users\someone\lab2"#
        );
        assert_eq!(
            name_folder(text, folder, "my lab"),
            r#"reading "my lab\runs\r1" and "my lab/data" and "my lab" and C:\Users\someone\lab2"#
        );
    }

    #[test]
    fn a_folder_is_found_in_any_case_of_its_letters() {
        let folder = Path::new(r"C:\Users\Someone\Lab");
        assert_eq!(
            name_folder(
                r#""c:\users\someone\lab\graphs\a.json" and C:\USERS\SOMEONE\LAB2"#,
                folder,
                "."
            ),
            r#""graphs\a.json" and C:\USERS\SOMEONE\LAB2"#
        );
        let folder = Path::new(r"C:\Users\Jürgen Ölmann\Lab");
        assert_eq!(
            name_folder(r"C:/USERS/JÜRGEN ÖLMANN/LAB/x", folder, "lab"),
            "lab/x"
        );
    }

    #[test]
    fn a_share_is_named_without_its_prefix_as_well() {
        let folder = Path::new(r"\\?\UNC\server\share\lab");
        let text = r"\\server\share\lab\recipes\a.json and \\?\UNC\server\share\lab";
        assert_eq!(
            name_folder(text, folder, "lab"),
            r"lab\recipes\a.json and lab"
        );
    }

    #[test]
    fn a_folder_with_hidden_characters_in_its_name_is_named_before_they_are_cleaned() {
        let folder = Path::new("C:\\Users\\some\u{202e}one\\lab");
        let text = "\"C:\\Users\\some\u{202e}one\\lab\\x\" failed";
        assert_eq!(name_folder(text, folder, "."), "\"x\" failed");
    }

    #[test]
    fn a_folder_inside_another_keeps_its_own_name() {
        let known = KnownFolders::default()
            .with(Path::new(r"C:\Users\someone"), USER_FOLDER)
            .with(Path::new(r"C:\Users\someone\lab"), ".");
        assert_eq!(
            known.name(r"C:\Users\someone\lab\a and C:\Users\someone\b"),
            r"a and ~\b"
        );
        assert!(known.reveals(r"c:/users/SOMEONE/x"));
        assert!(!known.reveals(r"D:\other\x"));
    }

    /// A text is searched only at the characters a folder begins with: those of every folder
    /// there is, at its root and below it, in either case.
    #[test]
    fn folders_that_begin_with_different_characters_are_all_found() {
        let known = KnownFolders::default()
            .with_written(r"C:\Users\someone", "<one>")
            .with_written(r"D:\Übung\lab", "<two>")
            .with_written(r"\\server\share\team\lab", "<three>");
        for (text, named) in [
            (r"in c:\users\someone\a", r"in <one>\a"),
            (r"in d:\übung\LAB\a", r"in <two>\a"),
            (r"in \\SERVER\share\team\lab\a", r"in <three>\a"),
            (r"in \\localhost\C$\USERS\someone\a", r"in <one>\a"),
            (r"in \\localhost\D$\ÜBUNG\lab\a", r"in <two>\a"),
            (r"in \\other\share\Team\lab\a", r"in <three>\a"),
        ] {
            assert_eq!(known.name(text), named, "{text}");
        }
    }

    #[test]
    fn a_path_written_with_a_step_back_is_named_by_where_it_leads() {
        let root = std::env::temp_dir().join(format!("easylabs-named-{}", std::process::id()));
        let inner = root.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        let known = KnownFolders::default().with(&root, "<root>");
        let written = format!("\"{}\\..\\inner\\x.txt\"", inner.display());
        let named = known.name(&written);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(named.replace('/', "\\"), "\"<root>\\inner\\x.txt\"");
    }

    /// Windows may give a folder a short name besides its own (`PASSWO~1`); a path written
    /// with it is named by the folder it leads to. A volume that keeps no short names has
    /// nothing to check.
    #[cfg(windows)]
    #[test]
    fn a_folder_written_by_its_short_name_is_named() {
        let root = std::env::temp_dir().join(format!("easylabs-short-{}", std::process::id()));
        let long = root.join("PASSWORT-7f3a with a long name");
        std::fs::create_dir_all(long.join("inner")).unwrap();
        let resolved = std::fs::canonicalize(&long).unwrap();
        let short = (1..=9)
            .map(|number| root.join(format!("PASSWO~{number}")))
            .find(|short| std::fs::canonicalize(short).is_ok_and(|found| found == resolved));
        let known = KnownFolders::default().with(&long, "<lab>");
        let named =
            short.map(|short| known.name(&format!("\"{}\\inner\\x.txt\" failed", short.display())));
        let _ = std::fs::remove_dir_all(&root);
        if let Some(named) = named {
            assert_eq!(named, "\"<lab>\\inner\\x.txt\" failed");
        }
    }

    /// A message is text from anywhere: a file of a project, a worker, a library. Naming
    /// the folders in it reads the text and the folders it knows, and nothing else: what it
    /// gives does not change with what is on the disk, so no path in a message is ever
    /// opened or looked at.
    #[test]
    fn naming_reads_the_text_alone_and_never_the_disk() {
        let root = std::env::temp_dir().join(format!("easylabs-pure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let known = root.join("known");
        let folders = KnownFolders::default().with(&known, "<known>");
        let text = format!(
            "\"{}\\gone\\..\\known\\x\" and \"{}\\elsewhere~1\\y\"",
            root.display(),
            root.display()
        );
        let before = folders.name(&text);
        std::fs::create_dir_all(known.join("x")).unwrap();
        std::fs::create_dir_all(root.join("gone")).unwrap();
        let after = folders.name(&text);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(before, after, "the naming changed with what is on the disk");
        assert!(before.starts_with("\"<known>\\x\" and"), "{before}");
    }

    /// The folder of the user, however a message writes it: with separators doubled as JSON
    /// and `{:?}` write them, at the end of a sentence, followed by any character that is
    /// no letter or digit, through `.` steps or the share of the drive, with a character
    /// in the text that hides itself. Once named and cleaned, none of them shows it.
    #[test]
    fn a_folder_is_found_however_a_message_writes_it() {
        let known = KnownFolders::default().with(Path::new(r"C:\Users\someone"), USER_FOLDER);
        for text in [
            r#""C:\\Users\\someone\\lab\\x.json""#,
            r"could not open the folder C:\Users\someone.",
            r"HOME=C:\Users\someone!",
            r"C:\Users\someone=x",
            r"C:\Users\someone|x",
            r"C:\Users\someone&x",
            r"C:\Users\someone*",
            r"C:\Users\.\someone\lab\x",
            r"C:/Users//someone/lab",
            r"\\localhost\C$\Users\someone\lab\x",
            r"\\?\UNC\localhost\c$\users\someone",
            "C:\\Users\\some\u{200b}one\\lab",
            "C:\\Users\\someone\u{2060}\\lab",
        ] {
            let shown = crate::text::clean_text(&known.name(text), true, 1_000);
            // Read as a person reads it: letters and digits, whatever stands between them.
            let letters: String = shown
                .chars()
                .filter(|character| character.is_alphanumeric())
                .collect::<String>()
                .to_lowercase();
            assert!(!letters.contains("someone"), "{text:?} became {shown:?}");
        }
        // Another folder whose name only begins like it stays as it is.
        assert_eq!(
            known.name(r"C:\Users\someone2\x and C:\Users\someones"),
            r"C:\Users\someone2\x and C:\Users\someones"
        );
    }

    /// The end of a text whose front was cut off, marked as cut, may begin inside a folder:
    /// what is left of the folder is named as well.
    #[test]
    fn the_rest_of_a_folder_at_the_front_of_a_cut_text_is_named() {
        let known = KnownFolders::default()
            .with(Path::new(r"C:\Users\someone"), USER_FOLDER)
            .with(Path::new(r"C:\Users\someone\lab"), ".");
        for text in [
            r"...sers\someone\lab\runs\r1\x failed",
            r"...someone\lab\runs\r1\x failed",
            r"...meone\other\x failed",
            r"...\someone\other\x failed",
            r#"the output ends with "...meone\other\x""#,
        ] {
            let named = known.name(text);
            assert!(!named.contains("meone"), "{text:?} became {named:?}");
        }
        assert_eq!(
            known.name(r"...ers\someone\lab\runs\r1 failed"),
            r"...runs\r1 failed"
        );
        // Without the mark nothing was cut: a word is a word.
        assert_eq!(known.name("meone failed"), "meone failed");
    }

    /// A text cut at its end, marked as cut, may end inside a folder: what is left of the
    /// folder is named, once it reaches into the second name below the root.
    #[test]
    fn the_start_of_a_folder_at_the_end_of_a_cut_text_is_named() {
        let known = KnownFolders::default().with(Path::new(r"C:\Users\someone"), USER_FOLDER);
        for text in [
            r"could not read C:\Users\som...",
            r#"the line begins with "{\"file\":\"C:\\Users\\someo...""#,
            r"could not read \\localhost\C$\Users\so...",
            "could not read C:\\Users\\Some\u{200b}o...",
        ] {
            let named = known.name(text);
            assert!(
                !named.contains("So") && !named.contains("so"),
                "{text:?} became {named:?}"
            );
            assert!(named.contains("~..."), "{text:?} became {named:?}");
        }
        // The real cutter leaves the mark.
        let cut = crate::text::clean_text(r"C:\Users\someone\lab\x.json", false, 14);
        assert_eq!(known.name(&cut), "~...");
        // A start that names no more than the folders above it stays as it is.
        assert_eq!(known.name(r"C:\Users\..."), r"C:\Users\...");
        assert_eq!(known.name(r"C:\Use..."), r"C:\Use...");
    }

    /// A text may have been cleaned (a hidden character written `?`) or made printable (one
    /// written as an escape) before it is named: the folder is found all the same.
    #[test]
    fn a_folder_is_found_in_a_text_cleaned_or_made_printable_before() {
        let known = KnownFolders::default().with(Path::new(r"C:\Users\someone"), USER_FOLDER);
        let hidden = "C:\\Users\\some\u{200b}one\\lab and C:\\Users\\someone\u{2060}\\x";
        for text in [
            crate::text::clean_text(hidden, false, 1_000),
            easylabs_ir::printable(hidden),
        ] {
            let named = known.name(&text);
            assert!(
                named.starts_with(r"~\lab and ~"),
                "{text:?} became {named:?}"
            );
            assert!(!named.contains("one"), "{text:?} became {named:?}");
        }
        let folder = KnownFolders::default().with(Path::new("C:\\Users\\some\u{202e}one"), "~");
        let cleaned = crate::text::clean_text("C:\\Users\\some\u{202e}one\\x", false, 1_000);
        assert_eq!(folder.name(&cleaned), r"~\x");
    }
}
