//! Pseudo texts, for looking at the window before a translation exists.
//!
//! A pseudo text is the real text with three changes: it stands in `[` and `]`, its letters
//! carry accents (`Save` becomes `Šåvé`), and it is two fifths longer. A text cut off at
//! the edge of a control loses its `]`; a text written into the code instead of a text file
//! has no brackets; letters outside ASCII show whether a font has them.

/// What fills the added length.
const FILL: char = '·';

/// The look-alike of `character` with an accent, or the character itself.
fn accented(character: char) -> char {
    match character {
        'a' => 'å',
        'e' => 'é',
        'i' => 'ï',
        'o' => 'ö',
        'u' => 'ü',
        'y' => 'ý',
        'c' => 'ç',
        'n' => 'ñ',
        's' => 'š',
        'z' => 'ž',
        'A' => 'Å',
        'E' => 'É',
        'I' => 'Ï',
        'O' => 'Ö',
        'U' => 'Ü',
        'Y' => 'Ý',
        'C' => 'Ç',
        'N' => 'Ñ',
        'S' => 'Š',
        'Z' => 'Ž',
        other => other,
    }
}

/// `text` with accented letters, without brackets or added length.
pub(crate) fn accent(text: &str) -> String {
    text.chars().map(accented).collect()
}

/// The fill that makes a text of `length` characters two fifths longer, rounded up and at
/// least one character, so that even a short text grows.
pub(crate) fn fill(length: usize) -> String {
    std::iter::repeat_n(FILL, (length * 2).div_ceil(5).max(1)).collect()
}

/// The pseudo text of `text`: in brackets, with accented letters and two fifths longer.
/// For texts that do not come from this crate; [`Texts::pseudo`](crate::Texts::pseudo)
/// does the same for every text here and leaves the placeholders alone.
///
/// ```
/// let text = easylabs_i18n::pseudo("Save");
/// assert!(text.starts_with("[Šåvé"));
/// assert!(text.ends_with(']'));
/// ```
pub fn pseudo(text: &str) -> String {
    format!("[{}{}]", accent(text), fill(text.chars().count()))
}
