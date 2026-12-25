//! Reading TOML from a file: a bound on its nesting, kept before the text becomes a tree, and
//! a message of bounded length for a text that is refused.
//!
//! The TOML library bounds the parts of one dotted name and the brackets inside each other
//! separately, so that together they multiply: a file of a few kilobytes gives thousands of
//! levels. Building, walking and freeing such a tree goes one call deeper per level, and a
//! full stack ends the program without a message. So the levels are counted in the text
//! itself, without recursion.

use crate::graph_error::short_message;
use serde::de::DeserializeOwned;
use std::mem;

/// The deepest nesting of tables and lists that [`check_toml_levels`] lets through. No file
/// of EasyLabs comes near it. It protects the stack of the program and therefore does not
/// depend on the safety profile.
pub const MAX_TOML_LEVELS: usize = 64;

/// A TOML text is nested more deeply than [`MAX_TOML_LEVELS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "line {line}: tables, lists and dotted names are nested more than {} levels deep",
    MAX_TOML_LEVELS
)]
pub struct TomlTooDeep {
    /// The line, counted from 1, on which the bound is passed.
    pub line: usize,
}

/// Refuses a TOML text that is nested more deeply than [`MAX_TOML_LEVELS`].
///
/// Has to be called before a text from a file is given to the TOML library. The levels are
/// estimated from above, also for a text that is not valid TOML, because the library builds
/// a tree from the valid rest of such a text before it refuses it. Text in quotation marks
/// and comments does not count.
pub fn check_toml_levels(text: &str) -> Result<(), TomlTooDeep> {
    match line_deeper_than(text, MAX_TOML_LEVELS) {
        Some(line) => Err(TomlTooDeep { line }),
        None => Ok(()),
    }
}

/// Reads a value from the TOML `text` of a file, within [`MAX_TOML_LEVELS`].
///
/// The error is a message that names the line and the column and says what is wrong. Unlike
/// the message of the TOML library it does not repeat the line, which may be as long as the
/// file, and it holds no hidden character.
pub fn read_toml<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    check_toml_levels(text).map_err(|error| error.to_string())?;
    toml::from_str(text).map_err(|error: toml::de::Error| {
        let message = short_message(error.message());
        let before = error.span().and_then(|span| text.get(..span.start));
        match before {
            Some(before) => {
                let line = before.matches('\n').count() + 1;
                let last = before.rsplit('\n').next().unwrap_or_default();
                let column = last.chars().count() + 1;
                format!("line {line}, column {column}: {message}")
            }
            None => message,
        }
    })
}

/// The document itself, or a bracket that is still open.
struct Frame {
    /// The byte that closes the bracket; the document has none.
    closer: Option<u8>,
    /// The levels above the values in it, without the names in it.
    above: usize,
    /// The most parts a dotted name in it has had, also in brackets closed since.
    longest: usize,
}

/// The first line of `text` on which the estimated nesting is deeper than `levels`.
///
/// The estimate never falls below the nesting of the tree the TOML library builds:
///
/// - A bracket stays open until its own closing bracket. The library ignores some brackets
///   of a damaged text, but never keeps one open that is closed here.
/// - A value is put below the longest name of its bracket, whichever name it belongs to: in
///   a damaged text a name and its value may stand apart.
/// - The longest name of the whole text counts twice more: once for the header `[a.b]` a
///   line stands under, once because each part of a name may lead through a list of tables,
///   which is a level of its own. Such a list is only made by a header, so there are no more
///   of them on a path than parts in the longest header.
fn line_deeper_than(text: &str, levels: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut inner = Frame {
        closer: None,
        above: 0,
        longest: 1,
    };
    let mut outer: Vec<Frame> = Vec::new();
    let mut longest_name = 1;
    let mut parts = 1;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let start = at;
        at += 1;
        match byte {
            b'"' | b'\'' => at = end_of_string(bytes, start),
            b'#' => at = end_of_run(bytes, at, b"\r\n"),
            b' ' | b'\t' => {}
            b'.' => {
                parts += 1;
                inner.longest = inner.longest.max(parts);
                longest_name = longest_name.max(parts);
            }
            b'[' | b'{' => {
                parts = 1;
                let opened = Frame {
                    closer: Some(if byte == b'[' { b']' } else { b'}' }),
                    above: inner.above + inner.longest,
                    longest: 1,
                };
                outer.push(mem::replace(&mut inner, opened));
            }
            b']' | b'}' => {
                parts = 1;
                if inner.closer == Some(byte)
                    && let Some(mut around) = outer.pop()
                {
                    around.longest = around.longest.max(inner.longest);
                    inner = around;
                }
            }
            b'=' | b',' | b'\r' | b'\n' => parts = 1,
            // A name without quotation marks, a number or a date. A quotation mark inside it
            // does not begin a string.
            _ => at = end_of_run(bytes, at, b".=,[]{} \t#\r\n"),
        }
        if inner.above + inner.longest + 2 * longest_name > levels {
            let before = &bytes[..start];
            return Some(before.iter().filter(|byte| **byte == b'\n').count() + 1);
        }
    }
    None
}

/// The first place from `at` on that holds one of the bytes `ends`, or the end of `bytes`.
fn end_of_run(bytes: &[u8], at: usize, ends: &[u8]) -> usize {
    bytes[at..]
        .iter()
        .position(|byte| ends.contains(byte))
        .map_or(bytes.len(), |length| at + length)
}

/// The place behind the string that begins with the quotation mark at `start`. A string of
/// one line that is not closed ends with its line, as for the TOML library.
fn end_of_string(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let many_lines = bytes[start..].starts_with(&[quote; 3]);
    let mut at = start + if many_lines { 3 } else { 1 };
    while let Some(&byte) = bytes.get(at) {
        if byte == b'\\' && quote == b'"' {
            let escaped = matches!(bytes.get(at + 1), Some(b'\\' | b'"'));
            at += if escaped { 2 } else { 1 };
        } else if many_lines && bytes[at..].starts_with(&[quote; 3]) {
            at += 3;
            // Up to two quotation marks may stand right before the closing three.
            let more = bytes[at..].iter().take(2);
            return at + more.take_while(|byte| **byte == quote).count();
        } else if !many_lines && byte == quote {
            return at + 1;
        } else if !many_lines && byte == b'\n' {
            return at;
        } else {
            at += 1;
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use toml::de::{DeTable, DeValue};

    /// How deep the TOML library nests `text`, with what it makes of a damaged text.
    fn levels_of(text: &str) -> usize {
        let (table, _) = DeTable::parse_recoverable(text);
        let mut deepest = 0;
        let mut open: Vec<(usize, &DeValue<'_>)> = Vec::new();
        for (_, value) in table.get_ref().iter() {
            open.push((1, value.get_ref()));
        }
        while let Some((level, value)) = open.pop() {
            deepest = deepest.max(level);
            match value {
                DeValue::Table(table) => {
                    for (_, value) in table.iter() {
                        open.push((level + 1, value.get_ref()));
                    }
                }
                DeValue::Array(items) => {
                    for value in items.iter() {
                        open.push((level + 1, value.get_ref()));
                    }
                }
                _ => {}
            }
        }
        deepest
    }

    fn assert_not_underestimated(text: &str) -> usize {
        let levels = levels_of(text);
        if let Some(below) = levels.checked_sub(1) {
            assert!(
                line_deeper_than(text, below).is_some(),
                "{levels} levels in {text:?}"
            );
        }
        levels
    }

    /// SplitMix64: small, and the same numbers on every machine.
    fn next(state: &mut u64) -> usize {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((z ^ (z >> 31)) >> 33).expect("31 bits")
    }

    #[test]
    fn the_estimate_is_never_below_what_the_library_builds() {
        let deeper = [
            "\na.b = ",
            "{a.b = ",
            "{a.b.c",
            "\n[[a.b]]\n",
            "\n[a.b.a]\n",
            "[",
        ];
        let others = [
            "a", "b", ".", "=", ",", "[", "]", "{", "}", "\n", "\r", " ", "#", "'", "\"", "1.5",
            "'''", "\"\"\"", "\\", "\"x.y\"", "[[", "]]", "}\n", "]\n", ", =", "= {",
        ];
        let mut state = 1;
        let mut deepest = 0;
        for _ in 0..30_000 {
            let mut text = String::new();
            for _ in 0..next(&mut state) % 40 {
                let from: &[&str] = if next(&mut state).is_multiple_of(3) {
                    &deeper
                } else {
                    &others
                };
                text.push_str(from[next(&mut state) % from.len()]);
            }
            deepest = deepest.max(assert_not_underestimated(&text));
        }
        assert!(deepest >= 6, "only {deepest} levels were reached");
    }

    #[test]
    fn a_name_apart_from_its_value_still_counts() {
        for between in ["\n", ",", "]", " # note\n", ", ] ,\n"] {
            let text = format!("z = {{a.a.a.a.a.a.a.a{between} = {{b = 1}}}}");
            assert_not_underestimated(&text);
            assert!(line_deeper_than(&text, 9).is_some(), "{text}");
        }
    }

    #[test]
    fn headers_lists_of_tables_and_names_add_up() {
        let text = "[[a]]\n[[a.a]]\n[[a.a.a]]\n[a.a.a.b]\nc.d.e = [{f.g = 1}]\n";
        assert_eq!(assert_not_underestimated(text), 13);
    }

    #[test]
    fn quoted_text_and_comments_do_not_count() {
        let dots = ".[{".repeat(500);
        for text in [
            format!("a = \"{dots}\""),
            format!("a = '{dots}'"),
            format!("a = \"\"\"\n{dots}\\\"\"\" {dots}\n\"\"\"\"\"\nb = 1"),
            format!("a = '''\n{dots}'' {dots}\n'''''\nb = 1"),
            format!("a = \"\\\\\" # {dots}\nb = 1"),
            format!("\"{dots}\" = 1"),
        ] {
            assert_eq!(check_toml_levels(&text), Ok(()), "{text}");
        }
    }

    #[test]
    fn what_a_person_writes_is_let_through() {
        let many = "[table]\nname = \"x\"\nvalues = [1.5, 2.5, [3, 4]]\nt = {a.b = 1}\n\n";
        assert_eq!(check_toml_levels(&many.repeat(2_000)), Ok(()));
        let lists = |depth: usize| format!("a = {}{}", "[".repeat(depth), "]".repeat(depth));
        assert_eq!(check_toml_levels(&lists(50)), Ok(()));
        assert_eq!(
            check_toml_levels(&format!("b = 1\n{}", lists(64))),
            Err(TomlTooDeep { line: 2 })
        );
    }
}
