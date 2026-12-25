//! Text from outside EasyLabs (names of runs, files, blocks, parameters, messages of the
//! core) made safe to show: nothing in it can hide itself, reorder what a person reads or
//! break a line, and nothing in it is longer than a line can hold.

use crate::UiTexts;
use crate::names::ListedRuns;

/// The most characters of one outside text the area shows; a longer text is cut and ends
/// in `…`.
pub const MAX_CHARS: usize = 120;

/// Whether `character` changes what a reader sees without showing itself: a control
/// character, a mark that changes the direction of writing, or a character without width.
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

/// `text`, which comes from outside EasyLabs, on one line: every hidden character (line
/// breaks and tabs included) written out as `[U+XXXX]`, and cut after [`MAX_CHARS`]
/// characters.
pub fn outside(text: &str) -> String {
    let mut shown = String::with_capacity(text.len().min(MAX_CHARS * 4));
    for (count, character) in text.chars().enumerate() {
        if count >= MAX_CHARS {
            shown.push('…');
            return shown;
        }
        if is_hidden(character) {
            shown.push_str(&format!("[U+{:04X}]", u32::from(character)));
        } else {
            shown.push(character);
        }
    }
    shown
}

/// The first 12 hex digits of a checksum, enough to tell two apart by eye; an outside text,
/// so it is made safe as well.
pub fn short_hash(sha256: &str) -> String {
    if sha256.is_empty() {
        return String::new();
    }
    let short: String = sha256.chars().take(12).collect();
    outside(&short)
}

/// What `run`, by its name in the files, is called: in every pane as in the table, which has
/// all the runs of `names` beside each other and tells those of one minute apart.
pub fn run_name(run: &str, names: &ListedRuns, texts: &UiTexts) -> String {
    outside(&names.name(run, texts))
}

/// [`run_name`] for a sentence that says "run" itself before it.
pub fn run_in_sentence(run: &str, names: &ListedRuns, texts: &UiTexts) -> String {
    outside(&names.name_in_sentence(run, texts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_written_out() {
        assert_eq!(outside("run\u{202e}1"), "run[U+202E]1");
        assert_eq!(outside("a\u{200b}b"), "a[U+200B]b");
        assert_eq!(outside("two\nlines"), "two[U+000A]lines");
        assert_eq!(outside("bell\u{7}"), "bell[U+0007]");
        assert_eq!(outside("Überanpassung"), "Überanpassung");
    }

    #[test]
    fn a_long_text_is_cut() {
        let long = "x".repeat(MAX_CHARS + 10);
        let shown = outside(&long);
        assert_eq!(shown.chars().count(), MAX_CHARS + 1);
        assert!(shown.ends_with('…'));
        assert_eq!(outside(&"y".repeat(MAX_CHARS)), "y".repeat(MAX_CHARS));
    }

    #[test]
    fn a_checksum_is_shortened() {
        assert_eq!(short_hash("0123456789abcdef0123"), "0123456789ab");
        assert_eq!(short_hash(""), "");
    }
}
