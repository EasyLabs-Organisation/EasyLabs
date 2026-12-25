//! One message per line: reading a bounded line and measuring the nesting of a message
//! before it is parsed.

use std::io::{self, BufRead};

/// What [`read_line`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Line {
    /// A line within the limit, without the line break and without a `\r` before it.
    Complete(Vec<u8>),
    /// A line longer than the limit. Its bytes were skipped up to the next line break, and
    /// no more than the limit was kept in memory.
    TooLong,
    /// The input is closed and no bytes are left.
    End,
}

/// Reads one line of at most `max_bytes` bytes. A last line without a line break counts as
/// a line.
pub(crate) fn read_line(input: &mut impl BufRead, max_bytes: usize) -> io::Result<Line> {
    let mut line = Vec::new();
    let mut overflow = false;
    let mut seen_any = false;
    loop {
        let available = match input.fill_buf() {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            return Ok(if !seen_any {
                Line::End
            } else {
                finish(line, overflow, max_bytes)
            });
        }
        seen_any = true;
        let newline = available.iter().position(|byte| *byte == b'\n');
        let take = newline.unwrap_or(available.len());
        // One byte of slack for a `\r` before the line break.
        if !overflow && line.len().saturating_add(take) > max_bytes.saturating_add(1) {
            overflow = true;
            line = Vec::new();
        }
        if !overflow {
            line.extend_from_slice(&available[..take]);
        }
        input.consume(take + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(finish(line, overflow, max_bytes));
        }
    }
}

/// The line that was read, without a last `\r`, or [`Line::TooLong`].
fn finish(mut line: Vec<u8>, overflow: bool, max_bytes: usize) -> Line {
    if overflow {
        return Line::TooLong;
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    if line.len() > max_bytes {
        Line::TooLong
    } else {
        Line::Complete(line)
    }
}

/// Whether arrays and objects in the JSON text `bytes` are nested deeper than `max_depth`.
///
/// It counts brackets outside of strings and does not check anything else; the parser
/// does that afterwards. It runs first so that a deeply nested message costs no stack.
pub(crate) fn deeper_than(bytes: &[u8], max_depth: usize) -> bool {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for byte in bytes {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                if depth > max_depth {
                    return true;
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(input: &[u8], max: usize) -> Vec<Line> {
        let mut reader = io::BufReader::with_capacity(4, input);
        let mut found = Vec::new();
        loop {
            match read_line(&mut reader, max) {
                Ok(Line::End) => return found,
                Ok(line) => found.push(line),
                Err(error) => panic!("reading failed: {error}"),
            }
        }
    }

    #[test]
    fn lines_are_split_at_line_breaks_and_lose_a_carriage_return() {
        assert_eq!(
            lines(b"ab\r\ncd\nef", 8),
            vec![
                Line::Complete(b"ab".to_vec()),
                Line::Complete(b"cd".to_vec()),
                Line::Complete(b"ef".to_vec())
            ]
        );
    }

    #[test]
    fn a_long_line_is_skipped_and_the_next_one_is_read() {
        assert_eq!(
            lines(b"abcdefghij\nok\n", 4),
            vec![Line::TooLong, Line::Complete(b"ok".to_vec())]
        );
        assert_eq!(lines(b"abcde\n", 4), vec![Line::TooLong]);
        assert_eq!(
            lines(b"abcd\r\n", 4),
            vec![Line::Complete(b"abcd".to_vec())]
        );
        assert_eq!(lines(b"abcdefgh", 4), vec![Line::TooLong]);
    }

    #[test]
    fn empty_input_ends_at_once() {
        assert_eq!(lines(b"", 4), Vec::new());
        assert_eq!(lines(b"\n", 4), vec![Line::Complete(Vec::new())]);
    }

    #[test]
    fn depth_counts_brackets_outside_strings() {
        assert!(!deeper_than(br#"{"a":[1,2]}"#, 2));
        assert!(deeper_than(br#"{"a":[[1]]}"#, 2));
        assert!(!deeper_than(br#"{"a":"[[[[\"[["}"#, 1));
    }
}
