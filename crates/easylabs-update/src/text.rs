//! Text from the answer of a server, made safe to show.
//!
//! Titles and notes of a release come from a server that is not trusted. Before they reach
//! a screen, every character a reader cannot see is taken out: control characters, marks
//! and overrides of the writing direction (which can make a text run backwards), zero-width
//! characters, tag characters and the like. Then the text is shortened. Nothing is
//! interpreted: Markdown and HTML stay plain text.

/// The most characters of the title of a release that are shown.
pub const MAX_TITLE_CHARS: usize = 120;

/// The most characters of the notes of a release that are shown.
pub const MAX_NOTES_CHARS: usize = 3000;

/// The most lines of the notes of a release that are shown.
pub const MAX_NOTES_LINES: usize = 40;

/// A text that was cleaned, and whether it had to be shortened.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cleaned {
    /// The text, safe to show as plain text.
    pub text: String,
    /// Whether something was cut off at the end.
    pub cut: bool,
}

/// Whether `character` changes what a reader sees without being seen itself, or breaks a
/// line where no line should break.
fn is_hidden(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            // Marks and overrides of the writing direction.
            '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
            // Zero-width characters, the word joiner, invisible operators, the byte order mark.
            | '\u{200B}'..='\u{200D}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}'
            // A soft hyphen, the Mongolian vowel separator and the Hangul fillers.
            | '\u{00AD}' | '\u{180E}' | '\u{115F}' | '\u{1160}' | '\u{3164}' | '\u{FFA0}'
            // Tag characters, which can spell text that is never drawn.
            | '\u{E0000}'..='\u{E007F}'
            // Variation selectors.
            | '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}'
            // Characters for interlinear notes and object replacement.
            | '\u{FFF9}'..='\u{FFFC}'
            // Line and paragraph separators.
            | '\u{2028}' | '\u{2029}'
        )
}

/// `text` as one line: hidden characters removed, every run of white space (line breaks
/// included) made one space, trimmed, and at most `max_chars` characters (the last one an
/// ellipsis when it was cut).
pub fn clean_line(text: &str, max_chars: usize) -> Cleaned {
    let mut line = String::with_capacity(text.len().min(4 * max_chars));
    let mut space = false;
    for character in text.chars() {
        if character.is_whitespace() || matches!(character, '\u{2028}' | '\u{2029}') {
            space = !line.is_empty();
        } else if !is_hidden(character) {
            if space {
                line.push(' ');
                space = false;
            }
            line.push(character);
        }
    }
    shorten(line, max_chars)
}

/// `text` cut to `max_chars` characters, the last of them an ellipsis, if it is longer.
fn shorten(text: String, max_chars: usize) -> Cleaned {
    if text.chars().count() <= max_chars {
        return Cleaned { text, cut: false };
    }
    let mut kept: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    kept.truncate(kept.trim_end().len());
    kept.push('…');
    Cleaned {
        text: kept,
        cut: true,
    }
}

/// `text` as a block of lines: line breaks kept (`\r\n`, `\r`, and the line and paragraph
/// separators become `\n`), tabs become a space, hidden characters removed, spaces at the
/// end of each line and more than one empty line in a row dropped, at most `max_lines`
/// lines and `max_chars` characters.
pub fn clean_block(text: &str, max_chars: usize, max_lines: usize) -> Cleaned {
    let unified = text
        .replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}', '\u{0085}'], "\n");
    let mut lines: Vec<String> = Vec::new();
    let mut cut = false;
    for raw in unified.split('\n') {
        let mut line = String::with_capacity(raw.len());
        for character in raw.chars() {
            if character == '\t' {
                line.push(' ');
            } else if !is_hidden(character) {
                line.push(character);
            }
        }
        line.truncate(line.trim_end().len());
        let blank = line.trim().is_empty();
        let after_blank = lines.last().is_none_or(|last: &String| last.is_empty());
        if blank && (after_blank || lines.len() == max_lines) {
            // No empty line at the start, never two in a row, none after the last line.
            continue;
        }
        if lines.len() == max_lines {
            cut = true;
            break;
        }
        lines.push(if blank { String::new() } else { line });
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    if cut {
        // The lines that were dropped: the last kept line ends with an ellipsis.
        if let Some(last) = lines.last_mut() {
            last.push('…');
        }
    }
    let joined = lines.join("\n");
    let shortened = shorten(joined, max_chars);
    Cleaned {
        cut: cut || shortened.cut,
        text: shortened.text,
    }
}
