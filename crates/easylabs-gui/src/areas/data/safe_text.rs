//! Text from a dataset is not to be trusted: entries, names and paths come from files of
//! anyone. Before the area shows such text, every character that could hide or reorder
//! what a person reads is written out, and the length is bounded.

use std::path::Path;

/// Whether `character` changes what a reader sees without showing itself: a control
/// character (escape sequences of terminals included), a mark that changes the direction
/// of writing, or a character without width.
fn is_hidden(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{00ad}'
                | '\u{034f}'
                | '\u{061c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// `text` with every hidden character written out as `[U+XXXX]`. Line breaks and tabs
/// stay as they are, so that an entry keeps its lines.
pub fn visible(text: &str) -> String {
    write_out(text, |character| {
        is_hidden(character) && character != '\n' && character != '\t'
    })
}

/// Like [`visible`], for text that must stay on one line, such as a name or a path: line
/// breaks and tabs are written out too.
pub fn visible_line(text: &str) -> String {
    write_out(text, is_hidden)
}

fn write_out(text: &str, hidden: impl Fn(char) -> bool) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in text.chars() {
        if hidden(character) {
            shown.push_str(&format!("[U+{:04X}]", u32::from(character)));
        } else {
            shown.push(character);
        }
    }
    shown
}

/// A text cut to a number of characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clipped {
    /// The text that is kept.
    pub text: String,
    /// How many characters were left out.
    pub left_out: usize,
}

/// The first `max_chars` characters of `text`, and how many were left out.
pub fn clip_chars(text: &str, max_chars: usize) -> Clipped {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => Clipped {
            text: text[..end].to_owned(),
            left_out: text[end..].chars().count(),
        },
        None => Clipped {
            text: text.to_owned(),
            left_out: 0,
        },
    }
}

/// `text` cut to at most `max_bytes` bytes at the end of a character; `true` if it was cut.
pub fn clip_bytes(mut text: String, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text, false);
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

/// Whether `path`, a path of a file of a project as the core names it, stays inside the
/// project folder: relative, written with `/`, without `..` and without a drive.
pub fn inside_project(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    !path.is_empty()
        && !path.starts_with('/')
        && !drive
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// The last part of `path`, after its last `/` or `\`.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The last name of `path`, on one line with nothing hidden in it. The folders above it are
/// never shown.
pub fn own_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    visible_line(&name.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_written_out() {
        assert_eq!(visible("a\u{202e}b"), "a[U+202E]b");
        assert_eq!(visible("a\u{1b}[31mb"), "a[U+001B][31mb");
        assert_eq!(visible("one\ntwo\tthree"), "one\ntwo\tthree");
        assert_eq!(visible_line("one\ntwo"), "one[U+000A]two");
        assert_eq!(visible("\u{feff}x\u{200b}"), "[U+FEFF]x[U+200B]");
    }

    #[test]
    fn clipping_keeps_whole_characters() {
        let cut = clip_chars("äöüß", 2);
        assert_eq!(cut.text, "äö");
        assert_eq!(cut.left_out, 2);
        assert_eq!(clip_chars("ab", 5).left_out, 0);
        let (text, cut) = clip_bytes("äöü".to_owned(), 3);
        assert_eq!((text.as_str(), cut), ("ä", true));
        assert_eq!(clip_bytes("ab".to_owned(), 2), ("ab".to_owned(), false));
    }

    #[test]
    fn only_paths_inside_the_project_count_as_inside() {
        assert!(inside_project("data/story/train.txt"));
        for outside in [
            "",
            "/etc/x",
            "../x",
            "data/../../x",
            "C:/x",
            "c:x",
            "data\\x",
            "data//x",
            "./x",
        ] {
            assert!(!inside_project(outside), "{outside}");
        }
        assert_eq!(file_name("data/story/train.txt"), "train.txt");
        assert_eq!(file_name("..\\..\\secret.txt"), "secret.txt");
    }
}
