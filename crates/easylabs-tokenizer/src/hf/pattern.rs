//! The split patterns this crate knows, matched by hand instead of by a regex engine.
//!
//! The library `tokenizers` cuts text with Oniguruma patterns. A general engine would be a
//! large dependency, so only the three patterns the supported models use are recognised, by
//! their exact text, and each is matched by code that follows the rules of the engine: the
//! alternatives are tried in order at each place, the first that matches wins, and each
//! quantifier is greedy and gives characters back only as far as the rest of its
//! alternative needs. Any other pattern is refused when the file is loaded.

use super::unicode::{is_letter, is_mark, is_number, is_space};

/// The GPT-2 pattern, used by the byte-level step when `use_regex` is set.
const GPT2: &str = r"'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+";
/// The pattern of Qwen2 and Qwen3.
const QWEN2: &str = r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+";
/// The pattern of Qwen3.5: as Qwen2, with marks (`\p{M}`) counted with the letters.
const QWEN35: &str = r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?[\p{L}\p{M}]+|\p{N}| ?[^\s\p{L}\p{M}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+";

/// One of the known split patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplitPattern {
    /// The GPT-2 pattern.
    Gpt2,
    /// The pattern of Qwen2 and Qwen3.
    Qwen2,
    /// The pattern of Qwen3.5.
    Qwen35,
}

impl SplitPattern {
    /// The known pattern with exactly this text.
    pub(crate) fn recognize(pattern: &str) -> Option<Self> {
        [Self::Gpt2, Self::Qwen2, Self::Qwen35]
            .into_iter()
            .find(|known| known.text() == pattern)
    }

    /// The text of the pattern, as it stands in the files.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Gpt2 => GPT2,
            Self::Qwen2 => QWEN2,
            Self::Qwen35 => QWEN35,
        }
    }

    /// Cuts `text` into the matches of the pattern and the gaps between them, as the
    /// `Isolated` behaviour does: every match and every gap is a piece of its own. The
    /// pieces are byte ranges, in order, and together cover the text.
    pub(crate) fn split(self, text: &str) -> Vec<(usize, usize)> {
        let mut pieces = Vec::new();
        let (mut at, mut gap) = (0, 0);
        while let Some(rest) = text.get(at..).filter(|rest| !rest.is_empty()) {
            crate::work::add(1);
            match self.match_at(rest) {
                Some(length) => {
                    if gap < at {
                        pieces.push((gap, at));
                    }
                    pieces.push((at, at + length));
                    at += length;
                    gap = at;
                }
                None => at += rest.chars().next().map_or(1, char::len_utf8),
            }
        }
        if gap < text.len() {
            pieces.push((gap, text.len()));
        }
        pieces
    }

    /// The length in bytes of the match that starts at the beginning of `rest`, if any.
    fn match_at(self, rest: &str) -> Option<usize> {
        match self {
            Self::Gpt2 => contraction(rest, false)
                .or_else(|| prefixed_run(rest, is_plain_space, is_letter))
                .or_else(|| prefixed_run(rest, is_plain_space, is_number))
                .or_else(|| prefixed_run(rest, is_plain_space, is_gpt2_other))
                .or_else(|| spaces_not_before_text(rest))
                .or_else(|| spaces(rest)),
            Self::Qwen2 => contraction(rest, true)
                .or_else(|| prefixed_run(rest, is_qwen_prefix, is_letter))
                .or_else(|| one(rest, is_number))
                .or_else(|| {
                    prefixed_run(rest, is_plain_space, is_gpt2_other)
                        .map(|length| length + line_ends(&rest[length..]))
                })
                .or_else(|| spaces_up_to_a_line_end(rest))
                .or_else(|| spaces_not_before_text(rest))
                .or_else(|| spaces(rest)),
            Self::Qwen35 => contraction(rest, true)
                .or_else(|| prefixed_run(rest, is_qwen_prefix, is_letter_or_mark))
                .or_else(|| one(rest, is_number))
                .or_else(|| {
                    prefixed_run(rest, is_plain_space, is_qwen35_other)
                        .map(|length| length + line_ends(&rest[length..]))
                })
                .or_else(|| spaces_up_to_a_line_end(rest))
                .or_else(|| spaces_not_before_text(rest))
                .or_else(|| spaces(rest)),
        }
    }
}

/// ` ` in the patterns: the space character only.
fn is_plain_space(character: char) -> bool {
    character == ' '
}

/// `[\r\n]`.
fn is_line_end(character: char) -> bool {
    matches!(character, '\r' | '\n')
}

/// `[^\s\p{L}\p{N}]`.
fn is_gpt2_other(character: char) -> bool {
    !is_space(character) && !is_letter(character) && !is_number(character)
}

/// `[^\s\p{L}\p{M}\p{N}]`.
fn is_qwen35_other(character: char) -> bool {
    is_gpt2_other(character) && !is_mark(character)
}

/// `[^\r\n\p{L}\p{N}]`.
fn is_qwen_prefix(character: char) -> bool {
    !is_line_end(character) && !is_letter(character) && !is_number(character)
}

/// `[\p{L}\p{M}]`.
fn is_letter_or_mark(character: char) -> bool {
    is_letter(character) || is_mark(character)
}

/// The bytes of the longest run of characters of the class at the start of `text`.
fn run(text: &str, class: impl Fn(char) -> bool) -> usize {
    let length = text
        .find(|character| !class(character))
        .unwrap_or(text.len());
    crate::work::add(length + 1);
    length
}

/// `class`: one character.
fn one(text: &str, class: impl Fn(char) -> bool) -> Option<usize> {
    text.chars()
        .next()
        .filter(|&character| class(character))
        .map(char::len_utf8)
}

/// `prefix?class+`: with the first character as prefix if the second is of the class,
/// otherwise without a prefix.
fn prefixed_run(
    text: &str,
    prefix: impl Fn(char) -> bool,
    class: impl Fn(char) -> bool + Copy,
) -> Option<usize> {
    let first = text.chars().next()?;
    let after = &text[first.len_utf8()..];
    if prefix(first) && after.chars().next().is_some_and(class) {
        return Some(first.len_utf8() + run(after, class));
    }
    Some(run(text, class)).filter(|&length| length > 0)
}

/// `[\r\n]*`.
fn line_ends(text: &str) -> usize {
    run(text, is_line_end)
}

/// `'s|'t|'re|'ve|'m|'ll|'d`, with `(?i:...)` when `ignore_case` is set. Under Unicode case
/// folding `s` also matches `ſ` (U+017F); the other letters only match their capitals.
fn contraction(text: &str, ignore_case: bool) -> Option<usize> {
    let rest = text.strip_prefix('\'')?;
    let same = |found: char, wanted: char| {
        if ignore_case {
            found.to_ascii_lowercase() == wanted || (wanted == 's' && found == 'ſ')
        } else {
            found == wanted
        }
    };
    ["s", "t", "re", "ve", "m", "ll", "d"]
        .into_iter()
        .find_map(|ending| {
            let mut chars = rest.chars();
            let mut length = 1;
            for wanted in ending.chars() {
                let found = chars.next().filter(|&found| same(found, wanted))?;
                length += found.len_utf8();
            }
            Some(length)
        })
}

/// `\s+`.
fn spaces(text: &str) -> Option<usize> {
    Some(run(text, is_space)).filter(|&length| length > 0)
}

/// `\s+(?!\S)`: the whole run of white space if it ends the text; before other text, the run
/// without its last character, if that leaves at least one.
fn spaces_not_before_text(text: &str) -> Option<usize> {
    let length = spaces(text)?;
    if length == text.len() {
        return Some(length);
    }
    let last = text[..length].chars().next_back().map_or(0, char::len_utf8);
    Some(length - last).filter(|&shorter| shorter > 0)
}

/// `\s*[\r\n]+`: the run of white space up to and including its last line end.
fn spaces_up_to_a_line_end(text: &str) -> Option<usize> {
    let length = spaces(text)?;
    text[..length].rfind(is_line_end).map(|at| at + 1)
}

#[cfg(test)]
mod tests;
